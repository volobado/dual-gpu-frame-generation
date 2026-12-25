//! Control panel.
use crate::{core::*, engine::*, faq::FAQ, gpu::*, prefs};
use eframe::egui::{self, Color32, RichText};
use std::sync::{atomic::*, Arc, Mutex};
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::*;

struct App { core: Arc<Mutex<Core>>, faq: bool, boot: bool }

/// Window and lock name; DUALGPU_INSTANCE lets you test a new build next to a running one.
fn title() -> String {
    format!("{APP}{}", std::env::var("DUALGPU_INSTANCE").unwrap_or_default())
}
/// No second copy: show the open window instead. Windows releases the lock even after a crash.
fn already_running() -> bool {
    unsafe {
        let lock = CreateMutexW(None, false, &HSTRING::from(format!("Local\\{}.panel", title())));
        let busy = GetLastError() == ERROR_ALREADY_EXISTS;
        if lock.is_err() || !busy { return false; } // the handle lives until the process ends
        for _ in 0..20 {
            if let Ok(h) = FindWindowW(w!("Window Class"), &HSTRING::from(title())) {
                reveal(h);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        true
    }
}

pub fn run() {
    let arg = |x: &str| std::env::args().any(|a| a == x);
    if already_running() { return; }
    let opt = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([470.0, 860.0]).with_min_inner_size([430.0, 500.0]).with_active(!arg("--tray"))
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("icon")),
        ..Default::default()
    };
    let faq = arg("--faq");
    let _ = eframe::run_native(&title(), opt, Box::new(move |cc| {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        cc.egui_ctx.set_zoom_factor(1.1);
        std::thread::spawn(|| { flow_code(); });
        let core = Core::new();
        let core = Arc::new(Mutex::new(core));
        let ctx = cc.egui_ctx.clone();
        HIDE_ONCE.store(arg("--tray"), Ordering::SeqCst);
        spawn_control(core.clone(), move || ctx.request_repaint());
        Ok(Box::new(App { core, faq, boot: autostart() }))
    }));
}

fn check(ui: &mut egui::Ui, a: &AtomicBool, text: &str) {
    let mut v = a.load(Ordering::Relaxed);
    ui.checkbox(&mut v, text);
    a.store(v, Ordering::Relaxed);
}
fn cards(ui: &mut egui::Ui, id: &str, list: &[Adapter], v: &mut usize) {
    egui::ComboBox::from_id_salt(id).selected_text(&list[*v].name).show_ui(ui, |ui| {
        for (i, c) in list.iter().enumerate() {
            ui.selectable_value(v, i, format!("{}{}", c.name, if c.display { " (monitor)" } else { "" }));
        }
    });
}

impl eframe::App for App {
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.core.lock().unwrap().shutdown();
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(400));
        let mut lock = self.core.lock().unwrap();
        let c = &mut *lock;
        let on = c.running();
        let st: Stats = c.sh.stats.lock().unwrap().clone();
        egui::CentralPanel::default().show(ctx, |ui| egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            ui.horizontal(|ui| {
                ui.heading("DualGPU: two cards, one game");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let t = if self.faq { "Back" } else { "?  FAQ" };
                    let b = egui::Button::new(RichText::new(t).strong().color(Color32::WHITE)).fill(Color32::from_rgb(45, 95, 190)).corner_radius(12.0);
                    if ui.add(b).on_hover_text("How to use it").clicked() { self.faq = !self.faq; }
                });
            });
            if self.faq { faq(ui); return; }
            if c.cards.len() < 2 { ui.colored_label(Color32::YELLOW, "Only one graphics card found: it works, but costs the game some FPS"); }
            ui.group(|ui| {
                ui.label(RichText::new("1. Game window").strong());
                let cur = c.wins.iter().find(|w| w.h == c.target).map(|w| w.title.clone()).unwrap_or("not selected".into());
                ui.add_enabled_ui(!on, |ui| egui::ComboBox::from_id_salt("win").width(400.0).selected_text(cur.chars().take(48).collect::<String>()).show_ui(ui, |ui| {
                    for w in &c.wins { ui.selectable_value(&mut c.target, w.h, w.title.chars().take(60).collect::<String>()); }
                }));
                ui.horizontal(|ui| {
                    ui.label("Generate on");
                    ui.add_enabled_ui(!on, |ui| cards(ui, "fg", &c.cards, &mut c.fg_card));
                });
                let game = c.game_exe.rsplit('\\').next().unwrap_or("").to_string();
                let t = if game.is_empty() { "Turn on automatically when the game is full screen".to_string() } else { format!("Turn on automatically: {game}") };
                ui.checkbox(&mut c.auto, t);
            });
            let (txt, col) = if on { ("TURN OFF", Color32::from_rgb(150, 50, 40)) } else { ("TURN ON", Color32::from_rgb(30, 120, 60)) };
            if ui.add_sized([ui.available_width(), 46.0], egui::Button::new(RichText::new(txt).size(20.0).strong().color(Color32::WHITE)).fill(col)).clicked() { c.toggle(); }
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(if st.state.is_empty() { "Off" } else { &st.state });
                if on {
                    ui.label(RichText::new(format!("Game {:.0} FPS  →  screen {:.0} FPS", st.game, st.out)).size(22.0).color(Color32::LIGHT_GREEN));
                    ui.label(format!("{:.0} generated frames/s, {} Hz monitor", st.gen, st.hz));
                    ui.label(format!("{:.1} ms of GPU work per frame, about {:.0} ms added latency", st.gpu_ms, st.delay_ms));
                }
            });
            ui.group(|ui| {
                ui.label(RichText::new("2. Mode").strong());
                check(ui, &c.sh.gen, "Frame generation");
                check(ui, &c.sh.split, "Compare: original on the left, generated on the right");
                check(ui, &c.sh.upscale, "Upscale to full screen (game in a smaller window)");
                check(ui, &c.sh.hud, "FPS counter over the game");
                check(ui, &c.sh.vectors, "Show detected motion (just for fun)");
            });
            ui.group(|ui| {
                ui.label(RichText::new("3. Which card runs the game").strong());
                match prefs::exe_of(c.target) {
                    Some(exe) if c.target != 0 => {
                        ui.label(exe.rsplit('\\').next().unwrap_or(""));
                        ui.horizontal(|ui| {
                            cards(ui, "gc", &c.cards, &mut c.game_card);
                            if ui.button("Pin").clicked() {
                                c.note = match prefs::set(&exe, Some(&c.cards[c.game_card])) { Ok(_) => "Pinned. Restart the game".into(), Err(e) => e.message() };
                            }
                            if ui.button("Reset").clicked() {
                                c.note = match prefs::set(&exe, None) { Ok(_) => "Windows decides again. Restart the game".into(), Err(e) => e.message() };
                            }
                        });
                        if prefs::twins(&c.cards) { ui.colored_label(Color32::YELLOW, "Your cards are identical, so Windows may mix them up. Check in Task Manager which card the game uses."); }
                    }
                    _ => { ui.label("Select the game window above"); }
                }
            });
            ui.group(|ui| {
                ui.label(RichText::new("Try it without a game").strong());
                ui.horizontal(|ui| {
                    ui.label("Render on");
                    cards(ui, "sc", &c.cards, &mut c.scene_card);
                    ui.spacing_mut().slider_width = 60.0;
                    ui.add(egui::Slider::new(&mut c.load, 1..=90).text("load"));
                });
                if c.scene.is_none() {
                    if ui.button("Start test scene").clicked() { c.run_scene(); }
                } else if ui.button("Close the scene").clicked() {
                    if let Some(mut s) = c.scene.take() { let _ = s.kill(); }
                }
            });
            if ui.checkbox(&mut self.boot, "Start with Windows (in the tray)").changed() {
                if let Err(e) = set_autostart(self.boot) { c.note = e.message(); }
                self.boot = autostart();
            }
            if !c.note.is_empty() { ui.colored_label(Color32::YELLOW, &c.note); }
            ui.label(RichText::new("Ctrl+Alt+G on/off in the active game, Ctrl+Alt+B compare").small());
            if c.keys_bad { ui.colored_label(Color32::YELLOW, "Some hotkeys are taken by another program"); }
            ui.label(RichText::new("Do not use it in online games with anti-cheat.").small().color(Color32::LIGHT_RED));
        }));
    }
}

fn faq(ui: &mut egui::Ui) {
    for (i, (q, a)) in FAQ.iter().enumerate() {
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            egui::CollapsingHeader::new(RichText::new(*q).strong().size(15.0)).id_salt(i).default_open((1..4).contains(&i)).show(ui, |ui| { ui.label(*a); });
        });
    }
}
