//! Generation pipeline: luma pyramid, motion search, in-between frame.
use crate::gpu::*;
use windows::core::Result;
use windows::Win32::Graphics::Direct3D11::ID3D11ComputeShader;

pub const LEVELS: usize = 4;
const RING: usize = 4;

struct Slot {
    rgb: Tex,
    y: Vec<Tex>,
    flow: Tex, // motion from the previous frame to this one, half resolution
    time: f64,
}
pub struct Fg {
    cs: [ID3D11ComputeShader; 6],
    slots: Vec<Slot>,
    raw: Vec<Tex>,
    med: Vec<Tex>,
    pub mid: Tex,
    pub n: usize, // frames accepted so far
    pub w: u32,
    pub h: u32,
}
impl Fg {
    pub fn new(g: &Gpu, w: u32, h: u32) -> Result<Fg> {
        let dims: Vec<(u32, u32)> = (1..=LEVELS).map(|l| ((w >> l).max(8), (h >> l).max(8))).collect();
        let grid = |d: (u32, u32)| (d.0.div_ceil(4), d.1.div_ceil(4));
        let mut slots = vec![];
        for _ in 0..RING {
            let y = dims.iter().map(|d| g.tex(d.0, d.1, R16, true)).collect::<Result<Vec<_>>>()?;
            let f = grid(dims[0]);
            slots.push(Slot { rgb: g.tex(w, h, BGRA, false)?, y, flow: g.tex(f.0, f.1, RG16, true)?, time: 0.0 });
        }
        let field = || dims.iter().map(|d| { let f = grid(*d); g.tex(f.0, f.1, RG16, true) }).collect::<Result<Vec<_>>>();
        Ok(Fg {
            cs: [g.shader("K_LUMA")?, g.shader("K_DOWN")?, g.shader("K_SEARCH")?, g.shader("K_MEDIAN")?, g.shader("K_WARP")?, g.shader("K_FINAL")?],
            slots, raw: field()?, med: field()?, mid: g.tex(w, h, RGBA, true)?, n: 0, w, h,
        })
    }
    /// Texture that receives the next captured frame.
    pub fn input(&self) -> &Tex {
        &self.slots[self.n % RING].rgb
    }
    pub fn latest(&self) -> &Tex {
        &self.slots[(self.n + RING - 1) % RING].rgb
    }
    pub fn commit(&mut self, g: &Gpu, time: f64, estimate: bool) {
        let i = self.n % RING;
        self.slots[i].time = time;
        self.n += 1;
        if !estimate {
            return;
        }
        let s = &self.slots[i];
        for l in 0..LEVELS {
            let (src, cs) = if l == 0 { (&s.rgb, &self.cs[0]) } else { (&s.y[l - 1], &self.cs[1]) };
            let d = &s.y[l];
            g.run(cs, &Params { size: [d.w, d.h], src: [src.w, src.h], ..Default::default() }, d, &[src]);
        }
        if self.n < 2 {
            return;
        }
        let a = &self.slots[(i + RING - 1) % RING];
        for l in (0..LEVELS).rev() {
            let (ya, yb) = (&a.y[l], &s.y[l]);
            let mut p = Params { size: [ya.w, ya.h], ..Default::default() };
            let mut src = vec![ya, yb];
            if l + 1 < LEVELS {
                let up = &self.med[l + 1];
                p.flags = 1;
                p.src = [up.w, up.h];
                src.push(up);
            }
            g.run(&self.cs[2], &p, &self.raw[l], &src);
            let out = if l == 0 { &s.flow } else { &self.med[l] };
            g.run(&self.cs[3], &Params { size: [out.w, out.h], ..Default::default() }, out, &[&self.raw[l]]);
        }
    }
    /// Build the picture for the moment `at`. Returns the position between two frames.
    pub fn render(&self, g: &Gpu, at: f64, split: f32, vectors: bool) -> f32 {
        let have = self.n.min(RING);
        let mut k = 0; // 0 = the newest pair
        while k + 2 < have && at < self.slots[(self.n + 2 * RING - 2 - k) % RING].time {
            k += 1;
        }
        let b = &self.slots[(self.n + 2 * RING - 1 - k) % RING];
        let a = if have < 2 { b } else { &self.slots[(self.n + 2 * RING - 2 - k) % RING] };
        let gap = b.time - a.time;
        let mut t = if gap <= 0.0 || gap > 0.25 { 1.0 } else { ((at - a.time) / gap).clamp(0.0, 1.0) as f32 };
        if t < 0.06 { t = 0.0 }
        if t > 0.94 { t = 1.0 }
        // "Original" side: the old frame stays until the next one is due.
        let p = Params { size: [self.w, self.h], src: [b.flow.w, b.flow.h], t, split, flags: if vectors { 2 } else { 0 }, ..Default::default() };
        let a_tex = if t >= 1.0 { &b.rgb } else { &a.rgb };
        g.run(&self.cs[4], &p, &self.mid, &[a_tex, &b.rgb, &b.flow]);
        t
    }
    pub fn finish(&self, g: &Gpu, src: &Tex, dst: &Tex, split: f32, sharp: f32, hud: &Tex, hud_rect: [f32; 4]) {
        let p = Params { size: [dst.w, dst.h], src: [src.w, src.h], split, sharp, hud: hud_rect, ..Default::default() };
        g.run(&self.cs[5], &p, dst, &[src, hud]);
    }
}
