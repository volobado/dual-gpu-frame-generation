//! Adapters, textures, shaders, GPU timing.
use windows::core::{Interface, Result, PCSTR};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

pub const BGRA: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
pub const RGBA: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
pub const R16: DXGI_FORMAT = DXGI_FORMAT_R16_FLOAT;
pub const RG16: DXGI_FORMAT = DXGI_FORMAT_R16G16_FLOAT;

#[derive(Clone)]
pub struct Adapter {
    pub ptr: IDXGIAdapter1,
    pub name: String,
    pub vendor: u32,
    pub device: u32,
    pub subsys: u32,
    pub display: bool,
    pub pci: Option<[u32; 3]>,
}
unsafe impl Send for Adapter {}

pub fn factory() -> Result<IDXGIFactory2> {
    unsafe { CreateDXGIFactory1() }
}

pub fn adapters() -> Vec<Adapter> {
    let mut out = vec![];
    let Ok(f) = factory() else { return out };
    let mut i = 0;
    while let Ok(a) = unsafe { f.EnumAdapters1(i) } {
        i += 1;
        let Ok(d) = (unsafe { a.GetDesc1() }) else { continue };
        if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            continue;
        }
        // Virtual displays create copies of the same card: those have no PCI address.
        let display = unsafe { a.EnumOutputs(0) }.is_ok();
        let pci = pci_address(d.AdapterLuid);
        if !display && pci.is_some_and(|p| p[0] == u32::MAX) {
            continue;
        }
        let raw = String::from_utf16_lossy(&d.Description);
        let raw = raw.trim_end_matches('\0').replace("NVIDIA GeForce ", "");
        let maker = match d.SubSysId & 0xffff {
            0x1043 => "ASUS ",
            0x19da => "Zotac ",
            0x1462 => "MSI ",
            0x1458 => "Gigabyte ",
            _ => "",
        };
        out.push(Adapter {
            name: format!("{maker}{raw}"),
            vendor: d.VendorId,
            device: d.DeviceId,
            subsys: d.SubSysId,
            display,
            pci,
            ptr: a,
        });
    }
    // Number identical cards.
    let names: Vec<String> = out.iter().map(|a| a.name.clone()).collect();
    for (i, a) in out.iter_mut().enumerate() {
        if names.iter().filter(|n| **n == names[i]).count() > 1 {
            a.name = format!("{} #{}", names[i], names[..=i].iter().filter(|n| **n == names[i]).count());
        }
    }
    out
}

/// Bus, device, function: unique for every physical card.
fn pci_address(luid: windows::Win32::Foundation::LUID) -> Option<[u32; 3]> {
    use windows::Wdk::Graphics::Direct3D::*;
    unsafe {
        let mut o = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, ..Default::default() };
        D3DKMTOpenAdapterFromLuid(&mut o).ok().ok()?;
        let mut v = [0u32; 3];
        let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: o.hAdapter, Type: KMTQAITYPE_ADAPTERADDRESS, pPrivateDriverData: v.as_mut_ptr() as _, PrivateDriverDataSize: 12 };
        let r = D3DKMTQueryAdapterInfo(&mut q);
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: o.hAdapter });
        r.is_ok().then_some(v)
    }
}

#[derive(Clone)]
pub struct Tex {
    pub tex: ID3D11Texture2D,
    pub srv: ID3D11ShaderResourceView,
    pub uav: Option<ID3D11UnorderedAccessView>,
    pub w: u32,
    pub h: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Params {
    pub size: [u32; 2],
    pub src: [u32; 2],
    pub t: f32,
    pub split: f32,
    pub flags: u32,
    pub sharp: f32,
    pub hud: [f32; 4],
}

pub struct Gpu {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub cb: ID3D11Buffer,
}

pub fn compile(src: &str, define: Option<&str>, entry: &str, target: &str) -> Result<Vec<u8>> {
    let c = |s: &str| std::ffi::CString::new(s).unwrap();
    let (entry, target, one) = (c(entry), c(target), c("1"));
    let def = define.map(c);
    let mut macros = vec![];
    if let Some(d) = &def {
        macros.push(D3D_SHADER_MACRO { Name: PCSTR(d.as_ptr() as _), Definition: PCSTR(one.as_ptr() as _) });
    }
    macros.push(D3D_SHADER_MACRO::default());
    let (mut code, mut log) = (None, None);
    unsafe {
        let r = D3DCompile(
            src.as_ptr() as _, src.len(), PCSTR::null(), Some(macros.as_ptr()), None::<&ID3DInclude>,
            PCSTR(entry.as_ptr() as _), PCSTR(target.as_ptr() as _), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0,
            &mut code, Some(&mut log),
        );
        let bytes = |b: &ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec();
        if let Err(e) = r {
            if let Some(l) = &log {
                eprintln!("{define:?}: {}", String::from_utf8_lossy(&bytes(l)));
            }
            return Err(e);
        }
        Ok(bytes(&code.unwrap()))
    }
}

const KERNELS: [&str; 6] = ["K_LUMA", "K_DOWN", "K_SEARCH", "K_MEDIAN", "K_WARP", "K_FINAL"];
/// Shaders are compiled once per launch, each in its own thread.
pub fn flow_code() -> &'static Vec<(&'static str, Vec<u8>)> {
    static C: std::sync::OnceLock<Vec<(&'static str, Vec<u8>)>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let t: Vec<_> = KERNELS.iter().map(|k| (*k, std::thread::spawn(move || compile(include_str!("flow.hlsl"), Some(k), "main", "cs_5_0").expect("shader")))).collect();
        t.into_iter().map(|(k, h)| (k, h.join().unwrap())).collect()
    })
}

impl Gpu {
    pub fn new(a: &Adapter) -> Result<Gpu> {
        let (mut dev, mut ctx) = (None, None);
        unsafe {
            D3D11CreateDevice(
                &a.ptr, D3D_DRIVER_TYPE_UNKNOWN, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx),
            )?;
            let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.unwrap(), ctx.unwrap());
            if let Ok(m) = ctx.cast::<ID3D11Multithread>() {
                let _ = m.SetMultithreadProtected(true);
            }
            let mut cb = None;
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: std::mem::size_of::<Params>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None, Some(&mut cb),
            )?;
            let mut smp = None;
            dev.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut smp),
            )?;
            ctx.CSSetConstantBuffers(0, Some(&[cb.clone()]));
            ctx.CSSetSamplers(0, Some(&[smp]));
            Ok(Gpu { dev, ctx, cb: cb.unwrap() })
        }
    }
    pub fn tex(&self, w: u32, h: u32, f: DXGI_FORMAT, uav: bool) -> Result<Tex> {
        let bind = D3D11_BIND_SHADER_RESOURCE.0 | if uav { D3D11_BIND_UNORDERED_ACCESS.0 } else { 0 };
        let d = D3D11_TEXTURE2D_DESC {
            Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: f,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: bind as u32,
            ..Default::default()
        };
        let (mut t, mut s, mut u) = (None, None, None);
        unsafe {
            self.dev.CreateTexture2D(&d, None, Some(&mut t))?;
            let t: ID3D11Texture2D = t.unwrap();
            self.dev.CreateShaderResourceView(&t, None, Some(&mut s))?;
            if uav {
                self.dev.CreateUnorderedAccessView(&t, None, Some(&mut u))?;
            }
            Ok(Tex { tex: t, srv: s.unwrap(), uav: u, w, h })
        }
    }
    pub fn staging(&self, w: u32, h: u32) -> Result<ID3D11Texture2D> {
        let d = D3D11_TEXTURE2D_DESC {
            Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: RGBA,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut t = None;
        unsafe { self.dev.CreateTexture2D(&d, None, Some(&mut t))? };
        Ok(t.unwrap())
    }
    /// Read an RGBA texture back to memory (waits for the GPU).
    pub fn read(&self, t: &Tex) -> Result<Vec<u8>> {
        let s = self.staging(t.w, t.h)?;
        unsafe {
            self.ctx.CopyResource(&s, &t.tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&s, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut out = Vec::with_capacity((t.w * t.h * 4) as usize);
            for y in 0..t.h {
                let p = (m.pData as *const u8).add((y * m.RowPitch) as usize);
                out.extend_from_slice(std::slice::from_raw_parts(p, (t.w * 4) as usize));
            }
            self.ctx.Unmap(&s, 0);
            Ok(out)
        }
    }
    pub fn shader(&self, define: &str) -> Result<ID3D11ComputeShader> {
        let code = &flow_code().iter().find(|c| c.0 == define).unwrap().1;
        let mut s = None;
        unsafe { self.dev.CreateComputeShader(code, None, Some(&mut s))? };
        Ok(s.unwrap())
    }
    pub fn run(&self, cs: &ID3D11ComputeShader, p: &Params, dst: &Tex, src: &[&Tex]) {
        unsafe {
            let c = &self.ctx;
            c.UpdateSubresource(&self.cb, 0, None, p as *const _ as _, 0, 0);
            c.CSSetShader(cs, None);
            let mut v: Vec<Option<ID3D11ShaderResourceView>> = src.iter().map(|t| Some(t.srv.clone())).collect();
            v.resize(3, None);
            c.CSSetShaderResources(0, Some(&v));
            let u = [dst.uav.clone()];
            c.CSSetUnorderedAccessViews(0, 1, Some(u.as_ptr()), None);
            c.Dispatch(dst.w.div_ceil(8), dst.h.div_ceil(8), 1);
            let none = [None];
            c.CSSetUnorderedAccessViews(0, 1, Some(none.as_ptr()), None);
            c.CSSetShaderResources(0, Some(&[None, None, None]));
        }
    }
}

/// How many milliseconds the GPU spends on our work.
pub struct GpuTimer {
    sets: Vec<[ID3D11Query; 3]>,
    pos: usize,
    pub ms: f64,
}
impl GpuTimer {
    pub fn new(g: &Gpu) -> Result<GpuTimer> {
        let q = |k| -> Result<ID3D11Query> {
            let mut o = None;
            unsafe { g.dev.CreateQuery(&D3D11_QUERY_DESC { Query: k, MiscFlags: 0 }, Some(&mut o))? };
            Ok(o.unwrap())
        };
        let mut sets = vec![];
        for _ in 0..8 {
            sets.push([q(D3D11_QUERY_TIMESTAMP_DISJOINT)?, q(D3D11_QUERY_TIMESTAMP)?, q(D3D11_QUERY_TIMESTAMP)?]);
        }
        Ok(GpuTimer { sets, pos: 0, ms: 0.0 })
    }
    pub fn begin(&mut self, g: &Gpu) {
        let s = &self.sets[self.pos % 8];
        unsafe {
            if self.pos >= 8 {
                let (mut d, mut a, mut b) = (D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default(), 0u64, 0u64);
                let no = D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32;
                let ok = g.ctx.GetData(&s[0], Some(&mut d as *mut _ as _), 16, no).is_ok()
                    && g.ctx.GetData(&s[1], Some(&mut a as *mut _ as _), 8, no).is_ok()
                    && g.ctx.GetData(&s[2], Some(&mut b as *mut _ as _), 8, no).is_ok();
                if ok && !d.Disjoint.as_bool() && d.Frequency > 0 && b > a {
                    let v = (b - a) as f64 * 1000.0 / d.Frequency as f64;
                    self.ms = if self.ms == 0.0 { v } else { self.ms * 0.95 + v * 0.05 };
                }
            }
            g.ctx.Begin(&s[0]);
            g.ctx.End(&s[1]);
        }
    }
    pub fn end(&mut self, g: &Gpu) {
        let s = &self.sets[self.pos % 8];
        unsafe {
            g.ctx.End(&s[2]);
            g.ctx.End(&s[0]);
        }
        self.pos += 1;
    }
}
