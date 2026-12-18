// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from LMB 862f596 launcher/apps/larp-launcher/src/gui.rs and
// gui/paint.rs. Keep the real frame packet, atlas, scaling, hit map, gamepad,
// D3D12 renderer and software fallback. Do not initialize the stock store.
use crate::{
    launch,
    preset::{PRESETS, Preset},
    profile::{self, Mode},
    window::Surface,
};
use anyhow::{Context, Result, bail, ensure};
use larp_ui::{
    hits::{HitMap, Part},
    primitives::{FramePacket, OutputSpec, Rect, SLOT_MIDDLE, Shape},
    raster::Image,
    text::TextSystem,
    theme::{Rgba, TypeToken},
    views::Painter,
};
use std::{
    fs::File,
    io::Write,
    path::Path,
    thread::{self, JoinHandle},
};

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Action {
    None,
    Play,
    Quit,
}
pub enum Input {
    Move(f32, f32),
    Down(f32, f32),
    Up(f32, f32),
    Wheel(f32),
    Key(u32),
    Char(char),
    Search,
    Pad(u16),
}
#[derive(PartialEq, Eq, Debug)]
enum Status {
    Checking,
    Ready(String),
    Blocked(String),
}
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Page {
    Home,
    Graphics,
    Profile,
}
const PLAY: u32 = 1;
const HOME: u32 = 20;
const GRAPHICS: u32 = 21;
const PROFILE: u32 = 22;
const GRAPHICS_ORDER: [u32; 8] = [HOME, GRAPHICS, PROFILE, 30, 31, 32, 33, PLAY];
const ORDER: [u32; 4] = [HOME, GRAPHICS, PROFILE, PLAY];
const WHITE: Rgba = Rgba::hex(0xfffaff);
const SUB: Rgba = Rgba::hex(0xc9c6dc);
const CYAN: Rgba = Rgba::hex(0x67f4ed);
const AMBER: Rgba = Rgba::hex(0xffc573);
const PANEL: Rgba = Rgba::hex(0x201c33);
const LINE: Rgba = Rgba::hex(0x4a415f);
const BASE: Rgba = Rgba::hex(0x100e20);
const DARK: Rgba = Rgba::hex(0x14090c);
const GRAD: [Rgba; 3] = [AMBER, Rgba::hex(0xff9184), Rgba::hex(0xff75b6)];
fn ty(size: f32) -> TypeToken {
    TypeToken {
        size,
        line: size * 1.43,
        semibold: true,
    }
}
fn label(p: &mut Painter, s: &str, x: f32, y: f32, size: f32, c: Rgba) {
    p.text(s, x, y, ty(size), c, false);
}
fn fit(p: &mut Painter, s: &str, w: f32, size: f32) -> String {
    let mut t: String = s.chars().take(160).collect();
    if p.measure(&t, ty(size), false) > w {
        while !t.is_empty() && p.measure(&t, ty(size), false) > w - 23. {
            t.pop();
        }
        t.push('…');
    }
    t
}
pub struct AppState {
    pub packet: FramePacket,
    pub text: Option<TextSystem>,
    pub backdrop: Image,
    pub bg_revision: u64,
    pub home_bg: bool,
    pub live_resize: bool,
    pub os_reduce: bool,
    pub animate: bool,
    hits: HitMap,
    mask: u32,
    seq: u64,
    focus: u32,
    hover: Option<u32>,
    down: Option<u32>,
    page: Page,
    status: Status,
    mode: Mode,
    preset: Preset,
    pending: Option<JoinHandle<Result<String>>>,
    requested: bool,
    notice: Option<String>,
}
impl AppState {
    fn new(mode: Mode, status: Status) -> Self {
        Self {
            packet: FramePacket::with_capacity(),
            text: Some(TextSystem::new()),
            backdrop: Image::new(0, 0),
            bg_revision: 0,
            home_bg: true,
            live_resize: false,
            os_reduce: false,
            animate: false,
            hits: HitMap::default(),
            mask: 0,
            seq: 0,
            focus: PLAY,
            hover: None,
            down: None,
            page: Page::Home,
            status,
            mode,
            preset: if mode.is_qa() {
                Preset::X
            } else {
                Preset::Baseline
            },
            pending: None,
            requested: false,
            notice: None,
        }
    }
    pub fn open(root: &Path) -> Result<Self> {
        let mode = match std::env::args().nth(1).as_deref() {
            Some("--qa-play") => Mode::Verify,
            Some("--qa-fsr") => Mode::VerifyFsr,
            _ => Mode::Desktop,
        };
        let mut app = Self::new(mode, Status::Checking);
        let path = root.to_owned();
        app.pending = Some(
            thread::Builder::new()
                .name("RDNA profile check".into())
                .spawn(move || {
                    launch::ensure_idle()?;
                    Ok(profile::check(&path, mode)?.adapter)
                })?,
        );
        Ok(app)
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn polling(&self) -> bool {
        self.busy()
    }
    pub fn poll(&mut self) -> Result<Action> {
        if self.pending.as_ref().is_some_and(JoinHandle::is_finished) {
            let result = self
                .pending
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Profile check interrupted")));
            self.status = match result {
                Ok(name) => Status::Ready(name),
                Err(e) => Status::Blocked(format!("{e:#}")),
            };
        }
        Ok(Action::None)
    }
    pub fn qa_ready(&self) -> bool {
        self.mode.is_qa()
            && !self.busy()
            && self.seq > 0
            && self.hits.stamp() == self.packet.stamp()
    }
    pub fn qa_action(&mut self) -> Action {
        if !self.qa_ready() || self.focus != PLAY || self.page != Page::Home {
            return Action::Quit;
        }
        self.activate(PLAY)
    }
    pub fn handle(&mut self, action: Result<Action>) -> Option<Action> {
        match action {
            Ok(Action::Play) if matches!(self.status, Status::Ready(_)) => {
                self.requested = true;
                Some(Action::Play)
            }
            Ok(Action::Quit) => Some(Action::Quit),
            Ok(_) => None,
            Err(e) => {
                self.toast(format!("{e:#}"), None);
                None
            }
        }
    }
    pub fn play_request(&self) -> Result<Option<(Mode, Preset)>> {
        if self.mode.is_qa() && !self.requested {
            if let Status::Blocked(s) = &self.status {
                bail!("{s}");
            }
            bail!("QA launch cancelled before handoff")
        }
        Ok(self.requested.then_some((self.mode, self.preset)))
    }
    pub fn toast(&mut self, s: String, _: Option<String>) {
        self.notice = Some(s)
    }
    pub fn log(&self, s: &str) {
        eprintln!("{s}");
    }
    pub fn tick(&self) -> bool {
        self.busy()
    }
    pub fn flush(&mut self) -> Result<()> {
        Ok(())
    } // This launcher owns no mutable LMB settings.
    pub fn activated(&mut self) {
        self.clear_pointer(true);
    }
    pub fn clear_pointer(&mut self, leave: bool) {
        self.down = None;
        if leave {
            self.hover = None;
        }
    }
    pub fn publish(&mut self, h: &HitMap, mask: u32) {
        self.hits.copy_display(h);
        self.mask = mask;
    }
    pub fn soft_publish(&mut self) {
        self.hits.copy_display(self.packet.hits());
        self.mask = self.packet.slot_mask();
    }
    pub fn software(&self) -> Image {
        larp_ui::raster::render(
            &self.packet,
            &self.backdrop,
            self.text.as_ref().unwrap().atlas().pixels(),
            larp_ui::text::ATLAS_SIZE,
            Default::default(),
        )
    }
    fn hit(&self, x: f32, y: f32) -> Option<u32> {
        self.hits
            .test(x, y, self.packet.stamp(), self.mask)
            .map(|h| h.node)
    }
    fn activate(&mut self, id: u32) -> Action {
        match id {
            PLAY if matches!(self.status, Status::Ready(_)) => return Action::Play,
            PLAY if self.mode.is_qa() && !self.busy() => return Action::Quit,
            HOME => self.page = Page::Home,
            GRAPHICS => self.page = Page::Graphics,
            PROFILE => self.page = Page::Profile,
            30..=33 if self.page == Page::Graphics && !self.mode.is_qa() => {
                self.preset = PRESETS[(id - 30) as usize]
            }
            _ => {}
        }
        Action::None
    }
    pub fn input(&mut self, input: Input) -> Result<Action> {
        let key = match input {
            Input::Move(x, y) => {
                self.hover = self.hit(x, y);
                return Ok(Action::None);
            }
            Input::Down(x, y) => {
                self.down = self.hit(x, y);
                return Ok(Action::None);
            }
            Input::Up(x, y) => {
                let hit = self.hit(x, y);
                if let Some(id) = self.down.take()
                    && hit == Some(id)
                {
                    self.focus = id;
                    return Ok(self.activate(id));
                }
                return Ok(Action::None);
            }
            Input::Key(k) => k,
            Input::Pad(b) => match b {
                1 => 38,
                2 => 40,
                4 => 37,
                8 => 39,
                4096 => 13,
                8192 => 27,
                _ => 0,
            },
            Input::Char(c) => match c {
                '1' => return Ok(self.activate(HOME)),
                '2' => return Ok(self.activate(GRAPHICS)),
                '3' => return Ok(self.activate(PROFILE)),
                _ => 0,
            },
            Input::Wheel(delta) => {
                if delta > 0. {
                    37
                } else {
                    39
                }
            }
            Input::Search => return Ok(self.activate(GRAPHICS)),
        };
        Ok(match key {
            27 | 8 if self.page != Page::Home => {
                self.page = Page::Home;
                self.focus = PLAY;
                Action::None
            }
            27 => Action::Quit,
            13 => self.activate(self.focus),
            9 | 37..=40 => {
                let order: &[u32] = if self.page == Page::Graphics && !self.mode.is_qa() {
                    &GRAPHICS_ORDER
                } else {
                    &ORDER
                };
                let idx = order.iter().position(|n| *n == self.focus).unwrap_or(0);
                self.focus = order[(idx
                    + if key == 37 || key == 38 {
                        order.len() - 1
                    } else {
                        1
                    })
                    % order.len()];
                Action::None
            }
            _ => Action::None,
        })
    }

    fn button(&self, p: &mut Painter, id: u32, r: Rect, text: &str, selected: bool) {
        let play = id == PLAY;
        let ready = matches!(self.status, Status::Ready(_));
        let highlight = self.hover == Some(id) || self.focus == id;
        let face = if play && ready {
            p.gradient(r, GRAD, 12., 14.);
            DARK
        } else {
            let color = if selected {
                CYAN
            } else if highlight {
                Rgba::hex(0x39334d)
            } else {
                PANEL
            };
            p.rect(r, color, 12.);
            if selected { DARK } else { WHITE }
        };
        if highlight && (!play || ready) {
            p.border(
                r.inset(-4., -4.),
                if play { WHITE } else { CYAN },
                2.,
                16.,
                None,
            );
        }
        let cx = r.x + r.w * 0.5;
        let cy = r.y + r.h * 0.5;
        if play && ready {
            p.shape(
                Rect::new(cx - 52., cy - 10., 17., 20.),
                Shape::TriangleRight,
                DARK,
            );
        }
        let size = if play && ready { 26. } else { 17. };
        p.text_center(
            text,
            cx + if play && ready { 12. } else { 0. },
            cy + size * 0.35,
            ty(size),
            face,
        );
        if !play || ready {
            p.hit(id, Part::Button, r);
        }
    }
    fn group(&self, p: &mut Painter, x: f32, y: f32, heading: &str, rows: &[(&str, &str)]) {
        let height = 104. + 54. * rows.len() as f32;
        p.rect(Rect::new(x, y, 570., height), PANEL, 20.);
        p.border(Rect::new(x, y, 570., height), LINE, 1., 20., None);
        label(p, heading, x + 28., y + 52., 25., WHITE);
        for (i, (name, val)) in rows.iter().enumerate() {
            let top = y + 78. + 54. * i as f32;
            p.rect(Rect::new(x + 28., top, 514., 1.), LINE, 0.);
            label(p, name, x + 28., top + 34., 17., SUB);
            p.text_right(val, x + 542., top + 34., ty(18.), WHITE, false);
        }
    }
    fn draw(&self, p: &mut Painter, x: f32, y: f32) {
        p.rect(
            Rect::new(0., 0., 1280. + 2. * x, y + 88.),
            BASE.with_alpha(248),
            0.,
        );
        p.gradient(Rect::new(x + 48., y + 25., 52., 36.), GRAD, 45., 9.);
        p.text_center("LMB", x + 74., y + 49., ty(16.), DARK);
        label(p, "Jjamppong", x + 114., y + 51., 25., WHITE);
        for (i, name) in ["Home", "Graphics", "Profile"].iter().enumerate() {
            let r = Rect::new(x + 410. + i as f32 * 144., y + 22., 126., 44.);
            self.button(p, HOME + i as u32, r, name, self.page as usize == i);
        }
        p.text_right("0.7.0  /  RDNA", x + 1232., y + 48., ty(17.), SUB, false);
        match self.page {
            Page::Home => {
                p.rect(
                    Rect::new(x + 48., y + 161., 540., 372.),
                    BASE.with_alpha(251),
                    24.,
                );
                label(
                    p,
                    &format!("{}    /    RADEON", self.preset.name().to_uppercase()),
                    x + 86.,
                    y + 224.,
                    18.,
                    CYAN,
                );
                label(p, "Jjamppong", x + 82., y + 316., 67., WHITE);
                label(p, "RDNA", x + 83., y + 380., 50., AMBER);
                label(
                    p,
                    "4K output    ·    FSR Quality    ·    RT on",
                    x + 86.,
                    y + 450.,
                    21.,
                    WHITE,
                );
                label(
                    p,
                    &format!("Mochi 1 pass    ·    {}", self.mode.provider()),
                    x + 86.,
                    y + 492.,
                    19.,
                    SUB,
                );
            }
            Page::Graphics => {
                label(p, "Graphics preset", x + 48., y + 136., 24., WHITE);
                p.text_right(
                    "Console reference    /    Unofficial    ·    Applies at launch",
                    x + 1232.,
                    y + 134.,
                    ty(17.),
                    SUB,
                    false,
                );
                for (i, preset) in PRESETS.into_iter().enumerate() {
                    self.button(
                        p,
                        30 + i as u32,
                        Rect::new(x + 48. + i as f32 * 300., y + 158., 284., 52.),
                        preset.name(),
                        self.preset == preset,
                    );
                }
                self.group(
                    p,
                    x + 48.,
                    y + 234.,
                    "Requested graphics",
                    &self.preset.summary(),
                );
                self.group(
                    p,
                    x + 662.,
                    y + 234.,
                    "Display & reconstruction",
                    &[
                        ("Output / input", "3840 × 2160 / 2560 × 1440"),
                        ("Upscaling / sharpening", "FSR 4.1.2 Quality / 0"),
                        ("Neural rendering", "Mochi 1 pass before SR"),
                        (
                            "AMDNR / engine FG",
                            &format!("{} / Off", self.mode.provider()),
                        ),
                    ],
                );
                p.rect(Rect::new(x + 49., y + 579., 8., 8.), AMBER, 4.);
                label(p, self.preset.note(), x + 70., y + 589., 17., WHITE);
            }
            Page::Profile => {
                self.group(
                    p,
                    x + 48.,
                    y + 132.,
                    "Local build",
                    &[
                        ("Base", "LMB 0.7.0 experimental"),
                        ("Engine", "Jjamppong RDNA"),
                        ("Revision", "4002ca9"),
                        ("Target", "Radeon RX 9070 XT"),
                        (
                            "Mode",
                            if self.mode.is_qa() {
                                "Entry check"
                            } else {
                                "Desktop"
                            },
                        ),
                        ("Updates", "Disabled"),
                    ],
                );
                self.group(
                    p,
                    x + 662.,
                    y + 132.,
                    "Session boundaries",
                    &[
                        ("Game source", "Read only"),
                        ("Saves", "Private copy"),
                        ("Settings", self.preset.name()),
                        ("Shader cache", "Private"),
                        ("Optional downloads", "Disabled"),
                        ("License", "GPL-3.0-or-later"),
                    ],
                );
            }
        }
        let panel = Rect::new(x + 48., y + 612., 1184., 136.);
        p.rect(panel, BASE.with_alpha(245), 20.);
        p.border(panel, LINE, 1., 20., None);
        let (status, description, accent, play) = match &self.status {
            Status::Checking => (
                "Checking local files",
                "Validating the engine, graphics profile and runtime.",
                SUB,
                "Checking…",
            ),
            Status::Blocked(reason) => ("Play unavailable", reason.as_str(), AMBER, "Unavailable"),
            Status::Ready(device) => (
                device.as_str(),
                if self.mode.is_qa() {
                    "FG comparison    /    Isolated test copy"
                } else {
                    "Hardware RT    ·    60 fps cap    ·    Borderless SDR    ·    RR off"
                },
                CYAN,
                "Play",
            ),
        };
        p.rect(Rect::new(x + 86., y + 656., 12., 12.), accent, 6.);
        label(p, status, x + 113., y + 670., 23., WHITE);
        let line = fit(p, self.notice.as_deref().unwrap_or(description), 760., 17.);
        label(p, &line, x + 113., y + 706., 17., SUB);
        self.button(
            p,
            PLAY,
            Rect::new(x + 928., y + 642., 268., 76.),
            play,
            false,
        );
    }
    pub fn paint(&mut self, spec: OutputSpec) -> Result<()> {
        let (w, h) = (spec.width, spec.height);
        ensure!(w > 0 && h > 0);
        if (self.backdrop.width, self.backdrop.height) != (w, h) {
            self.backdrop = larp_ui::backdrop::dusk(w, h);
            self.bg_revision += 1;
        }
        let s = (w as f32 / 1280.).min(h as f32 / 800.);
        let (x, y) = ((w as f32 / s - 1280.) / 2., (h as f32 / s - 800.) / 2.);
        self.seq += 1;
        let mut packet = std::mem::take(&mut self.packet);
        let mut text = self.text.take().unwrap();
        text.set_scale(s);
        packet.reset(spec, self.seq);
        let mut p = Painter::new(&mut packet, &mut text);
        p.s = s;
        p.begin_slot(SLOT_MIDDLE);
        self.draw(&mut p, x, y);
        let err = p.error();
        packet.finish();
        packet.require_atlas(text.atlas());
        self.packet = packet;
        self.text = Some(text);
        ensure!(err.is_none(), "Paint failed {err:?}");
        self.packet
            .validate(spec)
            .map_err(|e| anyhow::anyhow!("Packet {e:?}"))?;
        Ok(())
    }
}

// Render through the actual D3D12 window and exercise hit testing without
// dispatching Play. The only outputs are local screenshots of the launcher.
pub fn smoke(root: &Path) -> Result<()> {
    let ready = profile::check(root, Mode::Desktop)?;
    let mut app = AppState::new(Mode::Desktop, Status::Ready(ready.adapter));
    let mut surface = Surface::new(true)?;
    let mut log = File::create_new(root.join("launcher-ui.txt"))?;
    for (index, name) in ["home", "graphics", "profile"].iter().enumerate() {
        if index > 0 {
            let x = 473. + 144. * index as f32;
            app.input(Input::Down(x, 42.))?;
            ensure!(app.input(Input::Up(x, 42.))? == Action::None);
        }
        ensure!(app.page as usize == index);
        app.paint(OutputSpec::new(1280, 800, 1))?;
        let picture = surface
            .draw(&mut app, true)?
            .context("Missing UI capture")?;
        let mut dst = File::create_new(root.join(format!("launcher-{name}.png")))?;
        larp_ui::soft::encode_png(&picture, &mut dst)?;
        writeln!(log, "{name}\t{}", surface.name())?;
        ensure!(app.hit(1060., 678.) == Some(PLAY));
    }
    app.input(Input::Char('2'))?;
    app.paint(OutputSpec::new(1280, 800, 1))?;
    surface.draw(&mut app, false)?;
    for (index, name) in ["274", "s", "x", "pro"].into_iter().enumerate() {
        let x = 190. + 300. * index as f32;
        app.input(Input::Down(x, 180.))?;
        ensure!(app.input(Input::Up(x, 180.))? == Action::None && app.preset == PRESETS[index]);
        if index > 0 {
            app.paint(OutputSpec::new(1280, 800, 1))?;
            let picture = surface.draw(&mut app, true)?.context("Missing reference")?;
            let mut dst = File::create_new(root.join(format!("launcher-{name}.png")))?;
            larp_ui::soft::encode_png(&picture, &mut dst)?;
            writeln!(log, "{name}\t{}", surface.name())?;
        }
    }
    ensure!(app.input(Input::Down(1060., 678.))? == Action::None);
    ensure!(app.input(Input::Up(1060., 678.))? == Action::Play);
    ensure!(!app.requested);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qa_uses_a_published_button_and_does_not_run_on_error_or_a_tab_change() {
        let mut app = AppState::new(Mode::Verify, Status::Ready("AMD".into()));
        assert!(!app.qa_ready());
        app.paint(OutputSpec::new(1280, 800, 1)).unwrap();
        assert!(!app.qa_ready());
        app.soft_publish();
        assert!(app.qa_ready());
        assert_eq!(app.qa_action(), Action::Play);
        app.page = Page::Graphics;
        assert_eq!(app.qa_action(), Action::Quit);
        app.page = Page::Home;
        app.status = Status::Blocked("mismatch".into());
        assert_eq!(app.qa_action(), Action::Quit);
        assert!(app.play_request().is_err());
    }
    #[test]
    fn preflight_blocks_all_play_entrypoints() {
        let mut a = AppState::new(Mode::Desktop, Status::Checking);
        assert_eq!(a.input(Input::Key(13)).unwrap(), Action::None);
        assert!(a.handle(Ok(Action::Play)).is_none());
        a.status = Status::Blocked("invalid engine".into());
        assert_eq!(a.input(Input::Pad(4096)).unwrap(), Action::None);
        assert_eq!(a.play_request().unwrap(), None);
    }
    #[test]
    fn scaled_hit_map_requires_matching_down_and_up() {
        let mut a = AppState::new(Mode::Desktop, Status::Ready("AMD".into()));
        for (i, (w, h)) in [(960, 600), (1280, 800), (1600, 900)]
            .into_iter()
            .enumerate()
        {
            let s = (w as f32 / 1280.).min(h as f32 / 800.);
            let (x, y) = (
                (w as f32 - 1280. * s) / 2. + 1060. * s,
                (h as f32 - 800. * s) / 2. + 680. * s,
            );
            a.paint(OutputSpec::new(w, h, i as u32 + 1)).unwrap();
            assert!(a.hit(x, y).is_none());
            a.soft_publish();
            a.input(Input::Down(x, y)).unwrap();
            assert_eq!(a.input(Input::Up(4., 4.)).unwrap(), Action::None);
            a.input(Input::Down(x, y)).unwrap();
            assert_eq!(a.input(Input::Up(x, y)).unwrap(), Action::Play);
        }
    }
    #[test]
    fn selection_is_session_only_and_qa_is_locked() {
        let ready = || Status::Ready("gpu".into());
        let mut a = AppState::new(Mode::Desktop, ready());
        a.activate(GRAPHICS);
        a.focus = PROFILE;
        a.input(Input::Key(9)).unwrap();
        a.input(Input::Pad(8)).unwrap();
        a.input(Input::Pad(4096)).unwrap();
        assert_eq!(a.preset, Preset::S);
        a.input(Input::Key(27)).unwrap();
        a.activate(33);
        let action = a.input(Input::Key(13));
        a.handle(action);
        assert_eq!(a.play_request().unwrap(), Some((Mode::Desktop, Preset::S)));
        assert_eq!(
            AppState::new(Mode::Desktop, ready()).preset,
            Preset::Baseline
        );
        for mode in [Mode::Verify, Mode::VerifyFsr] {
            let mut qa = AppState::new(mode, ready());
            qa.activate(GRAPHICS);
            qa.activate(33);
            assert_eq!(qa.preset, Preset::X);
        }
    }
    #[test]
    fn keyboard_and_pad_select_tabs_and_return_to_play() {
        let mut a = AppState::new(Mode::Desktop, Status::Ready("AMD".into()));
        a.input(Input::Key(9)).unwrap();
        a.input(Input::Pad(8)).unwrap();
        a.input(Input::Pad(4096)).unwrap();
        assert_eq!(a.page, Page::Graphics);
        assert_eq!(a.input(Input::Key(27)).unwrap(), Action::None);
        let action = a.input(Input::Pad(4096));
        assert_eq!(a.handle(action), Some(Action::Play));
        assert_eq!(
            a.play_request().unwrap(),
            Some((Mode::Desktop, Preset::Baseline))
        );
    }
}
