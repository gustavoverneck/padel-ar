//! Calibração sem tocar no PC: achar o corpo, aprender a cor da raquete, testar o golpe.

use crate::render::ui::{u, Ui, BLUE, GREEN, INK, ORANGE, SOFT};
use crate::vision::{self, racket::ColorModel, Body, Frame, Vision};
use macroquad::prelude::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Body,
    Racket,
    Ready,
}

pub struct Calibration {
    /// Jogar com a mão: aprende a pele no rosto em vez da cor da raquete.
    hand: bool,
    step: Step,
    hold: f32,
    since: f64,
    opened: f64,
    /// O círculo já foi visto sem a raquete? Evita aprender a cor da parede.
    cleared: bool,
    hint: String,
    warn: Option<String>,
    swings: u32,
    flash: f32,
    seen: u64,
    best: Option<ColorModel>,
}

/// Onde o jogador põe a raquete: ao lado do ombro da mão dominante.
fn target(b: &Body, right: bool, aspect: f32) -> (Vec2, f32) {
    let s = b.scale();
    let p = b.shoulders() + vec2(if right { 1.45 } else { -1.45 } * s, 0.0);
    let r = (s * 0.11).clamp(0.02, 0.06);
    (vec2(p.x.clamp(r * 2.0, aspect - r * 2.0), p.y.clamp(r * 2.0, 1.0 - r * 2.0)), r)
}

impl Calibration {
    pub fn new(hand: bool) -> Self {
        Calibration {
            hand,
            step: Step::Body, hold: 0.0, since: vision::now(), opened: vision::now(), cleared: false, hint: String::new(),
            warn: None, swings: 0, flash: 0.0, seen: 0, best: None,
        }
    }

    fn go(&mut self, s: Step) {
        self.step = s;
        self.hold = 0.0;
        self.since = vision::now();
        self.hint.clear();
    }

    /// Devolve true quando o jogador está pronto.
    pub fn update(&mut self, v: &Vision, dt: f32, confirm: bool) -> bool {
        let t = v.shared.track.lock().unwrap();
        let (body, frame, racket) = (t.body, t.frame.clone(), t.racket);
        let swung = t.swings.len();
        drop(t);
        if swung > 0 {
            v.shared.track.lock().unwrap().swings.clear();
            self.swings += 1;
            self.flash = 1.0;
        }
        self.flash = (self.flash - dt * 1.6).max(0.0);
        let Some(f) = frame else { return false };
        let new = f.t.to_bits() != self.seen;
        self.seen = f.t.to_bits();
        let aspect = f.w as f32 / f.h as f32;
        let mut cal = *v.shared.calib.lock().unwrap();
        let Some(b) = body else {
            self.hold = 0.0;
            self.hint = "Não estou vendo você. Afaste-se até aparecer da cabeça ao quadril".into();
            return false;
        };
        match self.step {
            Step::Body => {
                let s = b.scale();
                self.hint = if s > 0.42 {
                    "Chegue um pouco para trás".into()
                } else if s < 0.10 {
                    "Chegue mais perto da câmera".into()
                } else {
                    "Fique parado no centro".into()
                };
                let good = (0.10..=0.42).contains(&s);
                self.hold = if good { self.hold + dt / 1.2 } else { 0.0 };
                if self.hold >= 1.0 {
                    cal.center_x = b.shoulders().x;
                    cal.scale = s;
                    cal.shirt = shirt_color(&f, &b);
                    if self.hand {
                        // Pele das bochechas, logo abaixo do nariz.
                        let face = b.j[vision::NOSE].p + vec2(0.0, s * 0.12);
                        match ColorModel::learn_skin(&f, face, (s * 0.10).max(0.015)) {
                            Ok(m) => {
                                let cov = m.coverage(&f);
                                self.warn = (cov > 0.06).then(|| "Há coisas da cor da pele no fundo: a mão pode se confundir. Mude o fundo ou use manga comprida".into());
                                cal.color = Some(m);
                            }
                            Err(e) => {
                                cal.color = None;
                                self.warn = Some(format!("{e}. Vou seguir só o seu pulso (menos preciso)"));
                            }
                        }
                        *v.shared.calib.lock().unwrap() = cal;
                        self.swings = 0;
                        self.go(Step::Ready);
                        return false;
                    }
                    *v.shared.calib.lock().unwrap() = cal;
                    self.go(Step::Racket);
                }
            }
            Step::Racket => {
                if confirm {
                    // Pular: segue só pelo pulso.
                    cal.color = None;
                    *v.shared.calib.lock().unwrap() = cal;
                    self.warn = Some("Sem cor: vou seguir só o seu pulso (menos preciso)".into());
                    self.go(Step::Ready);
                    return false;
                }
                let (p, r) = target(&b, cal.right_handed, aspect);
                if new {
                    match ColorModel::learn(&f, p, r) {
                        Err(e) => {
                            self.cleared = true;
                            self.hold = (self.hold - 0.15).max(0.0);
                            self.hint = e.into();
                        }
                        Ok(_) if !self.cleared => {
                            self.hint = "Tire a raquete do círculo e coloque de novo".into();
                        }
                        Ok(m) => {
                            self.hint = "Isso, segure aí".into();
                            self.best = Some(m);
                        }
                    }
                }
                if self.cleared && self.best.is_some() && self.hint.starts_with("Isso") {
                    self.hold += dt / 1.0;
                }
                if self.hold >= 1.0 {
                    let m = self.best.unwrap();
                    let cov = m.coverage(&f);
                    self.warn = (cov > 0.05).then(|| "Há muita coisa dessa cor na imagem: evite roupa ou parede igual à raquete".into());
                    cal.color = Some(m);
                    cal.center_x = b.shoulders().x;
                    cal.scale = b.scale();
                    *v.shared.calib.lock().unwrap() = cal;
                    self.swings = 0;
                    self.go(Step::Ready);
                }
            }
            Step::Ready => {
                let up = racket.is_some_and(|r| raised(&b, r.p));
                self.hold = if up { self.hold + dt / 1.0 } else { 0.0 };
                self.hint = if self.swings == 0 { "Dê um golpe de teste".into() } else { format!("Golpes sentidos: {}", self.swings) };
                if self.hold >= 1.0 || (confirm && vision::now() - self.since > 0.3) {
                    return true;
                }
            }
        }
        false
    }

    pub fn draw(&self, ui: &Ui, v: &Vision, cam: &Preview) {
        clear_background(Color::new(0.88, 0.95, 1.0, 1.0));
        let (w, h, k) = (screen_width(), screen_height(), u());
        let t = v.shared.track.lock().unwrap();
        let (body, racket, err, has) = (t.body, t.racket, t.error.clone(), t.frame.is_some());
        drop(t);
        let cal = *v.shared.calib.lock().unwrap();

        let n = match self.step { Step::Body => 0, Step::Racket => 1, Step::Ready => 2 };
        let title = ["Fique em frente à câmera", "Encoste a raquete no círculo", "Pronto para jogar!"][n];
        let title = if self.hand && n == 0 { "Fique em frente à câmera (sem raquete)" } else { title };
        ui.text(title, w * 0.5, 64.0 * k, 44.0, 0.5, INK);
        for i in 0..3 {
            let c = if i < n { GREEN } else if i == n { BLUE } else { Color::new(0.7, 0.8, 0.9, 1.0) };
            draw_circle(w * 0.5 + (i as f32 - 1.0) * 30.0 * k, 92.0 * k, 7.0 * k, c);
        }

        let ph = h - 250.0 * k;
        let pw = (ph * cam.aspect).min(w * 0.9);
        let ph = pw / cam.aspect;
        let (x, y) = ((w - pw) * 0.5, 112.0 * k);
        ui.panel(x - 8.0 * k, y - 8.0 * k, pw + 16.0 * k, ph + 16.0 * k);
        if let Some(e) = err {
            ui.text("Problema com a câmera", w * 0.5, y + ph * 0.42, 34.0, 0.5, ORANGE);
            ui.text(&e.chars().take(90).collect::<String>(), w * 0.5, y + ph * 0.52, 20.0, 0.5, SOFT);
            ui.text("Feche outros programas que usam a câmera. Esc volta ao menu, onde dá para jogar com o mouse.", w * 0.5, y + ph * 0.6, 20.0, 0.5, SOFT);
            return;
        }
        if !has {
            ui.text("Abrindo a câmera...", w * 0.5, y + ph * 0.5, 34.0, 0.5, SOFT);
            return;
        }
        cam.draw(x, y, pw, ph);
        let at = |p: Vec2| (x + p.x * ph, y + p.y * ph);
        if let Some(o) = v.shared.track.lock().unwrap().hand.filter(|o| vision::now() - o.t < 0.3) {
            draw_hand(&o, x, y, ph, k);
        }
        if let Some(b) = &body {
            draw_skeleton(b, x, y, ph, k);
            if self.step == Step::Racket {
                let (p, r) = target(b, cal.right_handed, cam.aspect);
                let (cx, cy) = at(p);
                let rr = r * ph;
                draw_circle_lines(cx, cy, rr + 4.0 * k, 5.0 * k, WHITE);
                let col = if self.hold > 0.0 { GREEN } else { ORANGE };
                draw_circle_lines(cx, cy, rr + 12.0 * k + (get_time() as f32 * 5.0).sin() * 3.0 * k, 5.0 * k, col);
            }
        }
        if let (Some(r), Step::Ready) = (racket, self.step) {
            let (cx, cy) = at(r.p);
            let c = if r.by_color { GREEN } else { ORANGE };
            draw_circle_lines(cx, cy, 22.0 * k + self.flash * 40.0 * k, (4.0 + self.flash * 8.0) * k, c);
        }
        if self.hold > 0.0 {
            let bw = pw * 0.5;
            draw_rectangle(w * 0.5 - bw * 0.5, y + ph - 26.0 * k, bw, 12.0 * k, Color::new(0.0, 0.0, 0.0, 0.35));
            draw_rectangle(w * 0.5 - bw * 0.5, y + ph - 26.0 * k, bw * self.hold.min(1.0), 12.0 * k, GREEN);
        }
        ui.text(&self.hint, w * 0.5, y + ph + 48.0 * k, 28.0, 0.5, INK);
        let foot = match self.step {
            Step::Body => "Esc: voltar",
            Step::Racket => "Use o lado colorido.  Enter: jogar sem a cor  ·  Esc: voltar",
            Step::Ready if self.hand => "Levante a mão acima da cabeça para começar (ou Enter)",
            Step::Ready => "Levante a raquete acima da cabeça para começar (ou Enter)",
        };
        let big = self.step == Step::Ready;
        ui.text(foot, w * 0.5, y + ph + 84.0 * k, if big { 26.0 } else { 20.0 }, 0.5, if big { BLUE } else { SOFT });
        let fps = v.shared.track.lock().unwrap().stats.cam_fps;
        let dark = (vision::now() - self.opened > 4.0 && fps < 24.0)
            .then(|| format!("Pouca luz: a câmera caiu para {fps:.0} fps. Acenda uma luz em você para reduzir o atraso"));
        if let Some(e) = dark.as_ref().or(self.warn.as_ref()) {
            ui.text(e, w * 0.5, y + ph + 112.0 * k, 19.0, 0.5, ORANGE);
        }
    }
}

pub fn raised(b: &Body, racket: Vec2) -> bool {
    let top = if b.ok(vision::NOSE) { b.j[vision::NOSE].p.y } else { b.shoulders().y - b.scale() * 0.6 };
    racket.y < top - b.scale() * 0.35
}

fn shirt_color(f: &Frame, b: &Body) -> [u8; 3] {
    let c = b.shoulders() + vec2(0.0, b.scale() * 0.45);
    let r = (b.scale() * 0.15 * f.h as f32) as i32;
    let (cx, cy) = ((c.x * f.h as f32) as i32, (c.y * f.h as f32) as i32);
    let (mut s, mut n) = ([0u32; 3], 0u32);
    for y in (cy - r).max(0)..(cy + r).min(f.h as i32) {
        for x in (cx - r).max(0)..(cx + r).min(f.w as i32) {
            let i = (y as usize * f.w + x as usize) * 3;
            (0..3).for_each(|k| s[k] += f.rgb[i + k] as u32);
            n += 1;
        }
    }
    if n == 0 {
        return [235, 80, 60];
    }
    // Clareia: webcam em sala de projetor costuma ver tudo escuro.
    let a = s.map(|v| v as f32 / n as f32);
    let k = (190.0 / a.iter().fold(1.0f32, |m, v| m.max(*v))).clamp(1.0, 2.2);
    a.map(|v| (v * k).min(255.0) as u8)
}

/// Esqueleto da mão (21 pontos do MediaPipe) sobre a imagem da câmera.
pub fn draw_hand(o: &vision::hand::HandObs, x: f32, y: f32, ph: f32, k: f32) {
    const BONES: [(usize, usize); 20] = [
        (0, 1), (1, 2), (2, 3), (3, 4), (0, 5), (5, 6), (6, 7), (7, 8), (5, 9), (9, 10),
        (10, 11), (11, 12), (9, 13), (13, 14), (14, 15), (15, 16), (13, 17), (0, 17), (17, 18), (18, 19),
    ];
    let at = |i: usize| (x + o.pts[i].x * ph, y + o.pts[i].y * ph);
    for (a, b) in BONES.iter().chain([(19, 20)].iter()) {
        let (p, q) = (at(*a), at(*b));
        draw_line(p.0, p.1, q.0, q.1, 2.0 * k, Color::new(0.3, 1.0, 0.5, 0.9));
    }
    for i in 0..21 {
        let p = at(i);
        draw_circle(p.0, p.1, 2.5 * k, Color::new(1.0, 0.35, 0.3, 1.0));
    }
}

pub fn draw_skeleton(b: &Body, x: f32, y: f32, ph: f32, k: f32) {
    use vision::*;
    let c = Color::new(1.0, 1.0, 1.0, 0.85);
    for (i, j) in [
        (L_SHOULDER, R_SHOULDER), (L_SHOULDER, L_ELBOW), (L_ELBOW, L_WRIST), (R_SHOULDER, R_ELBOW),
        (R_ELBOW, R_WRIST), (L_SHOULDER, L_HIP), (R_SHOULDER, R_HIP), (L_HIP, R_HIP),
    ] {
        if b.ok(i) && b.ok(j) {
            let (p, q) = (b.j[i].p, b.j[j].p);
            draw_line(x + p.x * ph, y + p.y * ph, x + q.x * ph, y + q.y * ph, 3.0 * k, c);
        }
    }
    for i in [NOSE, L_SHOULDER, R_SHOULDER, L_ELBOW, R_ELBOW, L_WRIST, R_WRIST, L_HIP, R_HIP] {
        if b.ok(i) {
            draw_circle(x + b.j[i].p.x * ph, y + b.j[i].p.y * ph, 5.0 * k, BLUE);
        }
    }
}

/// Textura com a imagem da câmera, atualizada só quando chega quadro novo.
#[derive(Default)]
pub struct Preview {
    tex: Option<Texture2D>,
    buf: Vec<u8>,
    t: f64,
    size: (usize, usize),
    pub aspect: f32,
}

impl Preview {
    pub fn update(&mut self, v: &Vision) {
        if self.aspect == 0.0 {
            self.aspect = 4.0 / 3.0;
        }
        let f = v.shared.track.lock().unwrap().frame.clone();
        let Some(f) = f.filter(|f| f.t != self.t) else { return };
        self.t = f.t;
        self.aspect = f.w as f32 / f.h as f32;
        self.buf.clear();
        self.buf.extend(f.rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]));
        match &self.tex {
            Some(t) if self.size == (f.w, f.h) => t.update_from_bytes(f.w as u32, f.h as u32, &self.buf),
            _ => {
                self.tex = Some(Texture2D::from_rgba8(f.w as u16, f.h as u16, &self.buf));
                self.size = (f.w, f.h);
            }
        }
    }
    pub fn draw(&self, x: f32, y: f32, w: f32, h: f32) {
        if let Some(t) = &self.tex {
            draw_texture_ex(t, x, y, WHITE, DrawTextureParams { dest_size: Some(vec2(w, h)), ..Default::default() });
        }
    }
}
