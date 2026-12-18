//! Padel AR: a webcam vê você e sua raquete de pingue-pongue; o jogo vai no projetor.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod calib;
mod game;
mod render;
mod vision;

use audio::Audio;
use calib::{draw_skeleton, raised, Calibration, Preview};
use game::table::{self as tt, Bot, Sample, TableGame};
use game::{Game, Level, MoveMode, Phase, PlayerInput, Swing};
use macroquad::prelude::*;
use render::ui::{rounded, u, Ui, BLUE, GREEN, INK, ORANGE, SOFT};
use render::Scene;
use std::time::Duration;
use vision::{Source, Vision};

struct Args {
    camera: u32,
    replay: Option<String>,
    vsync: bool,
    fps: f64,
    fullscreen: bool,
    start: Option<String>,
    stats: bool,
    quality: Option<usize>,
}

fn args() -> Args {
    let mut a = Args { camera: 0, replay: None, vsync: false, fps: 120.0, fullscreen: false, start: None, stats: false, quality: None };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        match k.as_str() {
            "--camera" => a.camera = it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--replay" => a.replay = it.next(),
            "--vsync" => a.vsync = true,
            "--fps" => a.fps = it.next().and_then(|v| v.parse().ok()).unwrap_or(120.0f64).clamp(30.0, 500.0),
            "--tela-cheia" => a.fullscreen = true,
            "--stats" => a.stats = true,
            "--qualidade" => a.quality = it.next().and_then(|v| v.parse().ok()).map(|q: usize| q.min(3)),
            "--iniciar" => a.start = it.next(), // demo | mouse | camera | mao
            _ => eprintln!("opção desconhecida: {k}"),
        }
    }
    a
}

fn conf() -> macroquad::conf::Conf {
    let a = args();
    macroquad::conf::Conf {
        miniquad_conf: Conf {
            window_title: "Padel AR".into(),
            window_width: 1280,
            window_height: 720,
            high_dpi: true,
            fullscreen: a.fullscreen,
            sample_count: 4,
            platform: miniquad::conf::Platform { swap_interval: Some(a.vsync as i32), ..Default::default() },
            ..Default::default()
        },
        draw_call_vertex_capacity: 10_000,
        draw_call_index_capacity: 60_000,
        ..Default::default()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Sport {
    Table,
    Padel,
}

#[derive(Clone, Copy)]
enum Act {
    Cam,
    Mouse,
    Sport,
    Control,
    Singles,
    Level,
    Mode,
    Games,
    Hand,
    Camera,
    Quit,
}

#[derive(PartialEq)]
enum Screen {
    Menu,
    Calib,
    Play,
}

struct Settings {
    level: Level,
    mode: MoveMode,
    games: u8,
    right: bool,
    camera: u32,
    /// Atraso que não dá para medir por dentro: exposição da webcam + projetor.
    lag_ms: f32,
    /// Ajusta `lag_ms` sozinho pelos golpes; desliga quando o jogador mexe.
    auto_lag: bool,
    singles: bool,
    sport: Sport,
    /// Jogar com a mão em vez da raquete.
    hand: bool,
}

/// Reduz a resolução interna se o PC não mantiver a fluidez, e devolve quando sobra.
struct Quality {
    level: usize,
    avg: f32,
    timer: f32,
    target: Option<RenderTarget>,
    fixed: bool,
}

impl Quality {
    const SCALE: [f32; 4] = [1.0, 0.75, 0.6, 0.45];

    /// `work`: segundos gastos no quadro, fora a espera do limitador.
    fn update(&mut self, work: f32, dt: f32) {
        self.avg += (work - self.avg) * 0.04;
        self.timer += dt;
        if self.fixed {
            return;
        }
        if self.timer > 2.0 && self.avg > 0.0185 && self.level < 3 {
            self.level += 1;
            self.timer = 0.0;
        } else if self.timer > 12.0 && self.avg < 0.005 && self.level > 0 {
            self.level -= 1;
            self.timer = 0.0;
        }
    }
    fn target(&mut self) -> Option<RenderTarget> {
        if self.level == 0 {
            self.target = None;
            return None;
        }
        let s = Self::SCALE[self.level];
        let (w, h) = ((screen_width() * s) as u32, (screen_height() * s) as u32);
        if self.target.as_ref().is_none_or(|t| t.texture.width() as u32 != w || t.texture.height() as u32 != h) {
            let t = render_target_ex(w.max(16), h.max(16), RenderTargetParams { sample_count: 1, depth: true });
            t.texture.set_filter(FilterMode::Linear);
            self.target = Some(t);
        }
        self.target.clone()
    }
}

/// Traduz a visão para a entrada do jogo. Feito no último instante antes de simular.
fn camera_input(v: &Vision, lag_ms: f32, last_id: &mut u32) -> (PlayerInput, bool) {
    let mut t = v.shared.track.lock().unwrap();
    let cal = *v.shared.calib.lock().unwrap();
    let now = vision::now();
    let mut i = PlayerInput::default();
    let mut up = false;
    if let Some(b) = t.body {
        let ahead = b.j[vision::L_SHOULDER].v.x + b.j[vision::R_SHOULDER].v.x;
        let x = b.shoulders().x + ahead * 0.5 * ((now - b.t) as f32).clamp(0.0, 0.1) * 0.7;
        i.body_x = (x - cal.center_x) / cal.scale * 0.5;
        let a = vision::arms_at(&t, cal.right_handed, now);
        (i.racket, i.main_arm, i.free_arm) = (a.racket, a.main, a.free);
        up = t.racket.is_some_and(|r| now - r.t < 0.4 && raised(&b, r.p));
    }
    let soft = vision::swing::SwingDetector::SOFT;
    let swing = |s: vision::SwingEvent| Swing {
        age: ((now - s.t) as f32 + lag_ms / 1000.0).min(0.35),
        dir: s.dir,
        power: ((s.speed - soft) / (19.0 - soft)).clamp(0.0, 1.0),
    };
    if let Some(s) = t.swings.drain(..).last() {
        *last_id = s.id;
        i.swing = Some(swing(s));
    }
    i.refine = t.swing_live.filter(|s| s.id == *last_id).map(swing);
    (i, up)
}

/// Raquete do jogador no plano da mesa (metros). `rk`: raquete em troncos a partir
/// dos ombros, y para cima. O corpo também desloca, mas pouco: no pingue-pongue
/// quase tudo é braço.
fn table_point(body_x: f32, rk: Vec2) -> Vec2 {
    vec2(body_x * 0.9 + rk.x * 0.42, 1.12 + rk.y * 0.40)
}

/// Raquete na tela: posição no plano, inclinação, eixo, velocidade (para a face),
/// sentido conhecido e avanço à frente do corpo (m).
type Shown = (Vec2, f32, Vec2, Vec2, bool, f32);

/// Estado da leitura da raquete/mão entre quadros.
#[derive(Default)]
struct TableInput {
    last: f64,
    last_hand: f64,
    est: vision::paddle::PaddleEstimator,
    /// Avanço do braço no referencial do corpo.
    reach: vision::reach::Reach,
    /// Normal da palma suavizada (modo mão) e quando foi vista.
    hand_n: Option<(f64, Vec3)>,
}

/// O que a tela mostra da sua raquete: suavizado, sem piscar quando a visão perde a
/// mão por um instante e sem a face virar de lado a cada quadro.
#[derive(Default)]
struct PaddleView {
    p: vision::OneEuro,
    n: Option<Vec3>,
    reach: f32,
    seen: f64,
    flip: Option<f64>,
    last: Option<Vec2>,
}

impl PaddleView {
    fn update(&mut self, now: f64, dt: f32, got: Option<(Vec2, Vec3, f32)>) -> Option<(Vec2, Vec3, f32)> {
        let Some((p, n, reach)) = got else {
            // Some por um instante: fica onde estava (até meio segundo).
            return self.last.filter(|_| now - self.seen < 0.5).map(|p| (p, self.n.unwrap_or(Vec3::NEG_Z), self.reach));
        };
        if now - self.seen > 0.5 {
            self.p.reset();
            self.n = None;
            self.reach = reach;
        }
        let p = self.p.update(now, p);
        let cur = self.n.unwrap_or(n);
        // Face virando para o outro lado: só vale se durar mais que um piscar.
        let target = if n.dot(cur) < 0.0 {
            let since = *self.flip.get_or_insert(now);
            if now - since < 0.12 { cur } else { n }
        } else {
            self.flip = None;
            n
        };
        let a = 1.0 - (-dt * 22.0).exp();
        self.n = Some(cur.lerp(target, a).normalize_or(target));
        self.reach += (reach - self.reach) * (1.0 - (-dt * 25.0).exp());
        self.seen = now;
        self.last = Some(p);
        Some((p, self.n.unwrap(), self.reach))
    }
}

/// Jogando com a mão, a mão é a raquete: face do tamanho da raquete do nível fácil
/// ou maior, e o ângulo da palma vale só em parte (o pulso não gira como um cabo).
const HAND_RADIUS: f32 = 1.3;
fn hand_face(n: Vec3) -> (f32, Vec2) {
    let (tilt, axis) = face_from(n);
    ((tilt * 0.6).min(0.6), axis)
}

fn new_table(set: &Settings, cam: bool) -> TableGame {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    let mut g = TableGame::new(set.level, set.games, false, seed);
    if set.hand && cam {
        g.radius *= HAND_RADIUS;
    }
    g
}

/// Ângulo da face a partir da normal da palma (câmera: x direita, y cima, z para ela).
fn face_from(n: Vec3) -> (f32, Vec2) {
    let tilt = n.z.clamp(-1.0, 1.0).acos();
    (if tilt < 0.08 { 0.0 } else { tilt }, vec2(n.x, n.y).normalize_or(Vec2::Y))
}

/// Amostras novas da raquete (com o instante de captura) e a raquete prevista para agora.
/// A mão em 3D (MediaPipe), quando vista, dá o ângulo com sentido. O avanço vem do
/// braço inteiro, no referencial do corpo (vale com a câmera em qualquer ângulo).
fn table_input(v: &Vision, st: &mut TableInput) -> (Vec<Sample>, Option<Shown>, bool) {
    let t = v.shared.track.lock().unwrap();
    let cal = *v.shared.calib.lock().unwrap();
    let Some(b) = t.body else { return (vec![], None, false) };
    let now = vision::now();
    let (sh, s) = (b.shoulders(), b.scale());
    let body_x = (sh.x - cal.center_x) / cal.scale * 0.5;
    let map = |p: Vec2| {
        let r = (p - sh) / s;
        table_point(body_x, vec2(r.x, -r.y))
    };
    let hand_mode = st.est.hand;
    let mut samples = vec![];
    // Mão 3D: ângulo de verdade (aberta ou fechada).
    let fresh_hand = t.hand.filter(|h| now - h.t < 0.2 && h.score > 0.6);
    for h in t.hands.iter().filter(|h| h.t > st.last_hand && h.score > 0.6) {
        let n = h.normal();
        let m = st.hand_n.filter(|m| hand_mode && h.t - m.0 < 0.5).map_or(n, |m| m.1.lerp(n, 0.5).normalize_or(n));
        st.hand_n = Some((h.t, m));
    }
    if let Some(l) = t.hands.back() {
        st.last_hand = st.last_hand.max(l.t);
    }
    // Avanço: a cada pose nova, com a mão do mesmo instante (se vista) para dizer se
    // o braço vai para a frente ou para trás.
    if b.t > st.reach.t {
        let cue = t
            .hands
            .iter()
            .filter(|h| h.score > 0.6 && (h.t - b.t).abs() < 0.08)
            .min_by(|x, y| (x.t - b.t).abs().total_cmp(&(y.t - b.t).abs()))
            .map(|h| vision::reach::HandCue { wrist: h.pts[0].truncate(), size: h.size() });
        // Ponto que bate: palma (7 cm além do punho) ou centro da raquete (17 cm).
        st.reach.update(&b, cal.right_handed, cue, if hand_mode { 0.07 } else { 0.17 });
    }
    st.est.arm(&b, cal.right_handed);
    // Modo mão: a marca já é a palma filtrada, a cada quadro da câmera; o ângulo fica
    // valendo meio segundo se a IA da mão piscar.
    let palm_face = st.hand_n.filter(|m| hand_mode && now - m.0 < 0.5).map(|m| hand_face(m.1));
    for o in t.paddle.iter().filter(|o| o.t > st.last) {
        let (reach, forward) = (st.reach.at(o.t), st.reach.vel);
        if hand_mode {
            let (tilt, axis) = palm_face.unwrap_or((0.0, Vec2::Y));
            samples.push(Sample { t: o.t, p: map(o.p), tilt, axis, forward, signed: true, reach });
            continue;
        }
        let pose = st.est.update(o, s);
        let mut smp = Sample { t: o.t, p: map(o.p), tilt: pose.tilt, axis: pose.axis, forward, signed: false, reach };
        if let Some(h) = fresh_hand {
            // Com a raquete na mão, a face fica paralela à palma.
            (smp.tilt, smp.axis) = face_from(h.normal());
            smp.signed = true;
        }
        samples.push(smp);
    }
    if let Some(l) = t.paddle.back() {
        st.last = st.last.max(l.t);
    }
    samples.sort_by(|a, b| a.t.total_cmp(&b.t));
    let vel = t.racket.map_or(Vec2::ZERO, |r| vec2(r.v.x, -r.v.y) / s * 0.42);
    let reach = st.reach.at(now);
    let shown = if hand_mode {
        // Sempre pelo mesmo caminho: a marca da palma; sem ela, o punho.
        let (tilt, axis) = palm_face.unwrap_or((0.0, Vec2::Y));
        let p = t.racket.filter(|r| now - r.t < 0.25).map(|r| map(r.p)).or_else(|| vision::arms_at(&t, cal.right_handed, now).racket.map(|r| table_point(body_x, r)));
        p.map(|p| (p, tilt, axis, vel, true, reach))
    } else {
        let face = fresh_hand.map(|h| face_from(h.normal()));
        vision::arms_at(&t, cal.right_handed, now).racket.map(|r| match face {
            Some((tilt, axis)) => (table_point(body_x, r), tilt, axis, vel, true, reach),
            None => (table_point(body_x, r), st.est.tilt(), st.est.axis(), vel, false, reach),
        })
    };
    let up = t.racket.is_some_and(|r| now - r.t < 0.4 && raised(&b, r.p))
        || fresh_hand.is_some_and(|h| raised(&b, h.palm()));
    (samples, shown, up)
}

/// Mouse: posição = raquete, clique = golpe na direção do movimento.
fn mouse_input(prev: &mut Vec2) -> PlayerInput {
    let m = Vec2::from(mouse_position());
    let q = vec2(m.x / screen_width() * 2.0 - 1.0, 1.0 - m.y / screen_height() * 2.0);
    let d = q - *prev;
    *prev = prev.lerp(q, 0.25);
    let hit = is_mouse_button_pressed(MouseButton::Left) || is_key_pressed(KeyCode::Space);
    PlayerInput {
        body_x: q.x * 1.6,
        racket: Some(vec2(q.x * 1.6 + 0.3, q.y * 1.6)),
        swing: hit.then(|| Swing { age: 0.0, dir: (d * 6.0 + vec2(q.x * 0.4, 0.25)).normalize_or_zero(), power: (0.35 + d.length() * 2.5).min(1.0) }),
        ..Default::default()
    }
}

fn hud_table(ui: &Ui, g: &TableGame) {
    let (h, k) = (screen_height(), u());
    ui.panel(24.0 * k, 22.0 * k, 260.0 * k, 104.0 * k);
    let serving = matches!(g.phase, tt::Phase::Serve { .. } | tt::Phase::Rally).then(|| g.server());
    for (t, name) in ["Você", "Léo"].iter().enumerate() {
        let y = (60.0 + 44.0 * t as f32) * k;
        if serving == Some(t) {
            draw_circle(48.0 * k, y - 9.0 * k, 7.0 * k, Color::new(1.0, 0.95, 0.9, 1.0));
            draw_circle_lines(48.0 * k, y - 9.0 * k, 7.0 * k, 1.5 * k, SOFT);
        }
        ui.text(name, 66.0 * k, y, 25.0, 0.0, INK);
        ui.text(&g.games[t].to_string(), 190.0 * k, y, 27.0, 0.5, SOFT);
        ui.text(&g.points[t].to_string(), 244.0 * k, y, 30.0, 0.5, if t == 0 { BLUE } else { ORANGE });
    }
    draw_line(40.0 * k, 74.0 * k, 268.0 * k, 74.0 * k, 1.5 * k, Color::new(0.8, 0.87, 0.93, 1.0));
    if !g.message.is_empty() {
        let c = match g.phase { tt::Phase::Over { team: 0, .. } => GREEN, tt::Phase::Over { .. } => ORANGE, _ => BLUE };
        ui.banner(&g.message, h * 0.22, 50.0, c);
    }
    if let Some(c) = g.contact.filter(|c| c.age < 0.6) {
        let (s, col) = if c.off < 0.4 { ("No centro!", GREEN) } else if c.off < 0.72 { ("Boa", BLUE) } else { ("Na borda", ORANGE) };
        let spin = if c.spin > 60.0 { " · topspin" } else if c.spin < -60.0 { " · backspin" } else { "" };
        ui.banner(&format!("{s}  {:.0} km/h{spin}", c.speed * 3.6), h * 0.40 - c.age * 40.0 * k, 30.0, col);
    }
}

/// Barra de avanço: mostra que a câmera está vendo o movimento em direção à mesa.
/// Quanto o braço está à frente do corpo (0 a 60 cm). A faixa verde é o avanço em que
/// a raquete fica no plano de rebatida.
fn forward_meter(ui: &Ui, reach: f32) {
    let k = u();
    let (x, y, w, h) = (screen_width() - 64.0 * k, screen_height() * 0.30, 22.0 * k, screen_height() * 0.40);
    rounded(x - 6.0 * k, y - 34.0 * k, w + 12.0 * k, h + 70.0 * k, 14.0 * k, Color::new(1.0, 1.0, 1.0, 0.85));
    draw_rectangle(x, y, w, h, Color::new(0.85, 0.9, 0.96, 1.0));
    let to_y = |r: f32| y + h - (r / 0.6).clamp(0.0, 1.0) * h;
    let mid = to_y(tt::REACH0);
    draw_rectangle(x, to_y(tt::REACH0 + 0.08), w, to_y(tt::REACH0 - 0.08) - to_y(tt::REACH0 + 0.08), Color::new(0.6, 0.85, 0.6, 0.6));
    let top = to_y(reach);
    let c = if reach > tt::REACH0 + 0.08 { ORANGE } else if reach > tt::REACH0 - 0.08 { GREEN } else { BLUE };
    draw_rectangle(x + w * 0.2, top, w * 0.6, y + h - top, c);
    draw_line(x - 3.0 * k, mid, x + w + 3.0 * k, mid, 2.0 * k, INK);
    ui.text("braço", x + w * 0.5, y - 12.0 * k, 15.0, 0.5, INK);
    ui.text(&format!("{:.0} cm", (reach * 100.0).max(0.0)), x + w * 0.5, y + h + 24.0 * k, 17.0, 0.5, INK);
}

fn hud(ui: &Ui, g: &Game) {
    let (h, k) = (screen_height(), u());
    let names = if g.singles { ["Você", "Léo"] } else { ["Você e Bia", "Léo e Nina"] };
    ui.panel(24.0 * k, 22.0 * k, 330.0 * k, 104.0 * k);
    for t in 0..2 {
        let y = (60.0 + 44.0 * t as f32) * k;
        if game::team_of(g.score.server()) == t {
            draw_circle(48.0 * k, y - 9.0 * k, 7.0 * k, Color::new(0.80, 0.88, 0.10, 1.0));
        }
        ui.text(names[t], 66.0 * k, y, 25.0, 0.0, INK);
        ui.text(&g.score.games[t].to_string(), 262.0 * k, y, 27.0, 0.5, SOFT);
        ui.text(g.score.label(t), 316.0 * k, y, 30.0, 0.5, if t == 0 { BLUE } else { ORANGE });
    }
    draw_line(40.0 * k, 74.0 * k, 338.0 * k, 74.0 * k, 1.5 * k, Color::new(0.8, 0.87, 0.93, 1.0));
    if !g.message.is_empty() {
        let c = match g.phase { Phase::Over { team: 0, .. } => GREEN, Phase::Over { .. } => ORANGE, _ => BLUE };
        ui.banner(&g.message, h * 0.27, 54.0, c);
    }
    if let Some((q, t)) = g.last_quality.filter(|q| q.1 < 0.7) {
        let (s, c) = if q > 0.75 { ("Perfeito!", GREEN) } else if q > 0.45 { ("Bom", BLUE) } else { ("Fora do tempo", ORANGE) };
        ui.banner(s, h * 0.86 - t * 40.0 * k, 34.0, c);
    }
}

fn draw_stats(ui: &Ui, v: Option<&Vision>, q: &Quality, set: &Settings) {
    let k = u();
    let mut l = vec![format!("jogo {} fps · {:.1} ms · qualidade {}%", get_fps(), q.avg * 1000.0, (Quality::SCALE[q.level] * 100.0) as i32)];
    if let Some(v) = v {
        let s = v.shared.track.lock().unwrap().stats.clone();
        l.push(format!("câmera {} · {:.0} fps reais", s.cam_desc, s.cam_fps));
        l.push(format!("raquete {:.1} ms · pose {:.0} ms a {:.0} Hz", s.track_ms, s.pose_ms, s.pose_hz));
        l.push(format!("mão 3D {:.0} ms a {:.0} Hz", s.hand_ms, s.hand_hz));
        l.push(format!("compensação [ ]: {:.0} ms{}", set.lag_ms, if set.auto_lag { " (automática)" } else { "" }));
    }
    let h = 26.0 * l.len() as f32 + 16.0;
    let y = screen_height() - (h + 16.0) * k;
    rounded(16.0 * k, y, 420.0 * k, h * k, 12.0 * k, Color::new(0.05, 0.1, 0.2, 0.72));
    for (i, s) in l.iter().enumerate() {
        ui.text(s, 30.0 * k, y + (28.0 + 26.0 * i as f32) * k, 17.0, 0.0, WHITE);
    }
}

#[macroquad::main(conf)]
async fn main() {
    let a = args();
    let ui = Ui::new();
    let mut audio = Audio::new().await;
    let mut scene = Scene::new();
    let mut set = Settings { level: Level::Normal, mode: MoveMode::Auto, games: 2, right: true, camera: a.camera, lag_ms: 70.0, auto_lag: true, singles: false, sport: Sport::Table, hand: false };
    let mut quality = Quality { level: a.quality.unwrap_or(0), avg: 0.008, timer: 0.0, target: None, fixed: a.quality.is_some() };
    let seed = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    let demo = |l, one| Game::new(l, MoveMode::Auto, 9, true, true, one, seed());

    let mut screen = Screen::Menu;
    let mut g = demo(Level::Normal, false);
    let table_demo = || TableGame::new(Level::Normal, 9, true, seed());
    let mut tg = table_demo();
    let mut bot = Bot::new(0.03, 0.0);
    let mut mouse_paddle: Option<Vec2> = None;
    let mut mouse_tilt = 0.3f32;
    let mut tin = TableInput::default();
    let mut paddle_view = PaddleView::default();
    let mut vis: Option<Vision> = None;
    let mut cal = Calibration::new(set.hand);
    let mut cam = Preview::default();
    let (mut sel, mut paused, mut show_cam, mut stats, mut full) = (0usize, false, true, a.stats, a.fullscreen);
    let mut mouse_prev = Vec2::ZERO;
    let mut swing_id = 0u32;
    let mut notice: Option<(String, f64)> = None;
    let mut raise_hold = 0.0f32;
    let mut auto = a.start.clone();
    let mut last = vision::now();
    let mut work = 0.004;
    let period = 1.0 / a.fps;

    loop {
        // Limitador ANTES de ler a entrada: a espera não vira atraso.
        // PC com folga roda a 240 fps: cada quadro sai mais fresco.
        let fast = a.fps == 120.0 && quality.level == 0 && quality.avg < 0.0022;
        let due = last + if fast { 1.0 / 240.0 } else { period };
        let wait = due - vision::now();
        if !a.vsync && wait > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(wait));
        }
        let t0 = vision::now();
        let dt = (t0 - last) as f32;
        last = t0;

        if is_key_pressed(KeyCode::F11) || is_key_pressed(KeyCode::F) {
            full = !full;
            set_fullscreen(full);
        }
        if is_key_pressed(KeyCode::F3) {
            stats = !stats;
        }
        if is_key_pressed(KeyCode::M) {
            audio.muted = !audio.muted;
        }
        if let (true, Some(v)) = (is_key_pressed(KeyCode::F9), &vis) {
            let msg = match vision::record::Recorder::create() {
                Ok(r) => {
                    let m = format!("Gravando 20 s em {}", r.path.display());
                    *v.shared.record.lock().unwrap() = Some(r);
                    m
                }
                Err(e) => format!("Não consegui gravar: {e}"),
            };
            notice = Some((msg, vision::now() + 5.0));
        }
        let enter = is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter);
        let esc = is_key_pressed(KeyCode::Escape);
        audio.set_music(screen == Screen::Menu);
        if let Some(v) = &vis {
            cam.update(v);
        }

        match screen {
            Screen::Menu => {
                let tgt = quality.target();
                if set.sport == Sport::Padel {
                    g.update(dt, &PlayerInput::default());
                    g.sfx.clear();
                    if matches!(g.phase, Phase::Finished { .. }) {
                        g = demo(Level::Normal, set.singles);
                    }
                    render_world(&quality, tgt, |d, t| scene.draw(&g, None, dt, d, t));
                } else {
                    let now = vision::now();
                    let smp = bot.step(&tg, now, dt);
                    tg.update(dt, now, &smp);
                    tg.sfx.clear();
                    if matches!(tg.phase, tt::Phase::Finished { .. }) {
                        tg = table_demo();
                    }
                    let face = Some((bot.p, tt::face_normal(0.35, Vec2::Y, Vec2::ZERO, 1.0, bot.p.x, false), bot.forward()));
                    render_world(&quality, tgt, |d, t| scene.draw_table(&tg, face, dt, d, t));
                }

                let padel = set.sport == Sport::Padel;
                let mut items: Vec<(&str, String, Act)> = vec![
                    ("Jogar com a webcam", String::new(), Act::Cam),
                    ("Jogar com o mouse", String::new(), Act::Mouse),
                    ("Esporte", if padel { "Padel" } else { "Pingue-pongue" }.into(), Act::Sport),
                    ("Jogar com", if set.hand { "A mão" } else { "Raquete" }.into(), Act::Control),
                ];
                if padel {
                    items.push(("Partida", if set.singles { "1 contra 1" } else { "Duplas" }.into(), Act::Singles));
                }
                items.push(("Dificuldade", match set.level { Level::Easy => "Fácil", Level::Normal => "Normal", Level::Hard => "Difícil" }.into(), Act::Level));
                if padel {
                    items.push(("Movimento", match set.mode { MoveMode::Auto => "Automático", MoveMode::Mixed => "Misto", MoveMode::Free => "Livre" }.into(), Act::Mode));
                }
                items.push((if padel { "Games para vencer" } else { "Games de 11 pontos" }, set.games.to_string(), Act::Games));
                items.push((if set.hand { "Mão que joga" } else { "Mão da raquete" }, if set.right { "Direita" } else { "Esquerda" }.into(), Act::Hand));
                items.push(("Câmera", set.camera.to_string(), Act::Camera));
                items.push(("Sair", String::new(), Act::Quit));
                let n_items = items.len();
                sel = sel.min(n_items - 1);
                let n_rows = n_items;
                let old = sel;
                if is_key_pressed(KeyCode::Down) || is_key_pressed(KeyCode::S) {
                    sel = (sel + 1) % n_rows;
                }
                if is_key_pressed(KeyCode::Up) || is_key_pressed(KeyCode::W) {
                    sel = (sel + n_rows - 1) % n_rows;
                }
                let k = u();
                let (pw, rh) = (470.0 * k, 50.0 * k);
                let ph = rh * n_rows as f32 + 150.0 * k;
                let (x, y) = (50.0 * k, (screen_height() - ph) * 0.5);
                ui.panel(x, y, pw, ph);
                ui.text("Padel AR", x + pw * 0.5, y + 72.0 * k, 56.0, 0.5, BLUE);
                ui.text("jogue com a raquete ou com a mão", x + pw * 0.5, y + 102.0 * k, 19.0, 0.5, SOFT);
                let m = Vec2::from(mouse_position());
                let moved = mouse_delta_position() != Vec2::ZERO;
                let mut act = enter || is_key_pressed(KeyCode::Right);
                for (i, (name, val, _)) in items.iter().enumerate() {
                    let ry = y + 122.0 * k + rh * i as f32;
                    let over = Rect::new(x, ry, pw, rh).contains(m);
                    if over && moved {
                        sel = i;
                    }
                    if over && is_mouse_button_pressed(MouseButton::Left) {
                        sel = i;
                        act = true;
                    }
                    let on = sel == i;
                    if on {
                        rounded(x + 20.0 * k, ry + 3.0 * k, pw - 40.0 * k, rh - 6.0 * k, 20.0 * k, BLUE);
                    }
                    let (c, c2) = if on { (WHITE, WHITE) } else { (INK, BLUE) };
                    ui.text(name, x + 44.0 * k, ry + 34.0 * k, 26.0, 0.0, c);
                    ui.text(val, x + pw - 44.0 * k, ry + 34.0 * k, 26.0, 1.0, c2);
                }
                if old != sel {
                    audio.one(&audio.click, 0.35);
                }
                let (mut go_cam, mut go_mouse) = (false, false);
                if act {
                    audio.one(&audio.ok, 0.5);
                    match items[sel].2 {
                        Act::Cam => go_cam = true,
                        Act::Mouse => go_mouse = true,
                        Act::Sport => {
                            set.sport = if padel { Sport::Table } else { Sport::Padel };
                            set.games = set.games.min(3);
                            tg = table_demo();
                            g = demo(Level::Normal, set.singles);
                        }
                        Act::Control => set.hand = !set.hand,
                        Act::Singles => {
                            set.singles = !set.singles;
                            g = demo(Level::Normal, set.singles);
                        }
                        Act::Level => set.level = match set.level { Level::Easy => Level::Normal, Level::Normal => Level::Hard, Level::Hard => Level::Easy },
                        Act::Mode => set.mode = match set.mode { MoveMode::Auto => MoveMode::Mixed, MoveMode::Mixed => MoveMode::Free, MoveMode::Free => MoveMode::Auto },
                        Act::Games => set.games = match (set.games, padel) { (1, _) => 2, (2, _) => 3, (3, true) => 6, _ => 1 },
                        Act::Hand => set.right = !set.right,
                        Act::Camera => set.camera = (set.camera + 1) % 4,
                        Act::Quit => break,
                    }
                }
                match auto.take().as_deref() {
                    Some("camera") => go_cam = true,
                    Some("mao") => {
                        set.hand = true;
                        go_cam = true;
                    }
                    Some("mouse") => go_mouse = true,
                    _ => {}
                }
                if go_cam {
                    drop(vis.take()); // solta a câmera antes de reabrir
                    let src = match &a.replay { Some(p) => Source::Replay(p.into()), None => Source::Camera(set.camera) };
                    let v = Vision::start(src);
                    {
                        let mut c = v.shared.calib.lock().unwrap();
                        c.right_handed = set.right;
                        c.hand = set.hand;
                    }
                    vis = Some(v);
                    cam = Preview::default();
                    cal = Calibration::new(set.hand);
                    screen = Screen::Calib;
                } else if go_mouse {
                    g = Game::new(set.level, set.mode, set.games, set.right, false, set.singles, seed());
                    tg = new_table(&set, vis.is_some());
                    mouse_paddle = None;
                    paused = false;
                    screen = Screen::Play;
                }
                if esc && screen == Screen::Menu {
                    sel = n_rows - 1;
                }
            }
            Screen::Calib => {
                let v = vis.as_ref().expect("calibração usa a câmera");
                let ready = cal.update(v, dt, enter);
                cal.draw(&ui, v, &cam);
                if ready {
                    let c = *v.shared.calib.lock().unwrap();
                    let f = |b: u8| b as f32 / 255.0;
                    scene.shirt = Color::new(f(c.shirt[0]), f(c.shirt[1]), f(c.shirt[2]), 1.0);
                    if let Some(m) = c.color {
                        let q = [m.d.x + 1.0 / 3.0, m.d.y + 1.0 / 3.0, 1.0 / 3.0 - m.d.x - m.d.y];
                        let mx = q.iter().fold(0.01f32, |a, b| a.max(*b));
                        scene.racket_color = Color::new(0.88 * (q[0] / mx).max(0.15), 0.88 * (q[1] / mx).max(0.15), 0.88 * (q[2] / mx).max(0.15), 1.0);
                    }
                    g = Game::new(set.level, set.mode, set.games, set.right, false, set.singles, seed());
                    tg = new_table(&set, vis.is_some());
                    tg.lag = set.lag_ms as f64 / 1000.0;
                    tin = TableInput { last: vision::now(), last_hand: vision::now(), ..Default::default() };
                    paddle_view = PaddleView::default();
                    tin.est.hand = set.hand;
                    v.shared.track.lock().unwrap().swings.clear();
                    audio.one(&audio.ok, 0.6);
                    paused = false;
                    raise_hold = 0.0;
                    screen = Screen::Play;
                }
                if esc {
                    vis = None;
                    g = demo(Level::Normal, set.singles);
                    screen = Screen::Menu;
                }
            }
            Screen::Play => {
                if is_key_pressed(KeyCode::C) {
                    show_cam = !show_cam;
                }
                if is_key_pressed(KeyCode::LeftBracket) {
                    set.auto_lag = false;
                    set.lag_ms = (set.lag_ms - 10.0).max(0.0);
                }
                if is_key_pressed(KeyCode::RightBracket) {
                    set.auto_lag = false;
                    set.lag_ms = (set.lag_ms + 10.0).min(250.0);
                }
                if esc {
                    paused = !paused;
                }
                let tgt = quality.target();
                let up = if set.sport == Sport::Padel {
                    let (input, up) = match &vis {
                        Some(v) => camera_input(v, set.lag_ms, &mut swing_id),
                        None => (mouse_input(&mut mouse_prev), false),
                    };
                    if !paused {
                        g.update(dt, &input);
                    }
                    // Golpes sempre atrasados = projetor ou câmera mais lentos que o previsto.
                    if let (Some(early), true, true) = (g.timing.take(), set.auto_lag, vis.is_some()) {
                        set.lag_ms = (set.lag_ms - early.clamp(-0.15, 0.15) * 1000.0 * 0.15).clamp(20.0, 200.0);
                    }
                    for e in std::mem::take(&mut g.sfx) {
                        audio.play(e);
                    }
                    render_world(&quality, tgt, |d, t| scene.draw(&g, Some(&input), dt, d, t));
                    hud(&ui, &g);
                    up
                } else {
                    let now = vision::now();
                    let (samples, shown, up) = match &vis {
                        Some(v) => table_input(v, &mut tin),
                        None => {
                            let m = Vec2::from(mouse_position());
                            let p = vec2((m.x / screen_width() * 2.0 - 1.0) * 1.0, 1.55 - m.y / screen_height() * 1.1);
                            // Roda do mouse inclina a face (abre/fecha), para testar sem câmera.
                            let tilt = &mut mouse_tilt;
                            *tilt = (*tilt + mouse_wheel().1.signum() * 0.08).clamp(-0.9, 0.9);
                            let vel = mouse_paddle.map_or(Vec2::ZERO, |q| (p - q) / dt.max(1e-3));
                            mouse_paddle = Some(p);
                            let axis = vec2(0.0, if *tilt >= 0.0 { 1.0 } else { -1.0 });
                            let s = Sample { t: now, p, tilt: tilt.abs(), axis, forward: 0.0, signed: true, reach: tt::REACH0 };
                            (vec![s], Some((p, tilt.abs(), axis, vel, true, tt::REACH0)), false)
                        }
                    };
                    if vis.is_some() {
                        // O jogo calibra o atraso; [ ] continua valendo como ajuste manual.
                        if set.auto_lag {
                            set.lag_ms = (tg.lag * 1000.0) as f32;
                        }
                        tg.lag = set.lag_ms as f64 / 1000.0;
                        tg.auto_lag = set.auto_lag;
                    } else {
                        tg.lag = 0.010;
                    }
                    if !paused {
                        tg.update(dt, now, &samples);
                    }
                    for e in std::mem::take(&mut tg.sfx) {
                        audio.play(e);
                    }
                    let _ = mouse_paddle;
                    let face = shown.map(|(p, tilt, axis, vel, signed, reach)| (p, tt::face_normal(tilt, axis, vel, tg.live.ball.p.y, p.x, signed), reach));
                    let face = paddle_view.update(now, dt, face);
                    render_world(&quality, tgt, |d, t| scene.draw_table(&tg, face, dt, d, t));
                    hud_table(&ui, &tg);
                    if let Some((_, _, reach)) = face {
                        forward_meter(&ui, reach);
                    }
                    up
                };
                let k = u();
                if let (Some(v), true) = (&vis, show_cam) {
                    let h = 150.0 * k;
                    let w = h * cam.aspect;
                    let (x, y) = (screen_width() - w - 26.0 * k, 26.0 * k);
                    ui.panel(x - 6.0 * k, y - 6.0 * k, w + 12.0 * k, h + 12.0 * k);
                    cam.draw(x, y, w, h);
                    let t = v.shared.track.lock().unwrap();
                    if let Some(b) = &t.body {
                        draw_skeleton(b, x, y, h, k * 0.6);
                    }
                    if let Some(o) = t.hand.filter(|o| vision::now() - o.t < 0.3) {
                        calib::draw_hand(&o, x, y, h, k * 0.6);
                    }
                    if let Some(r) = &t.racket {
                        draw_circle_lines(x + r.p.x * h, y + r.p.y * h, 9.0 * k, 3.0 * k, if r.by_color { GREEN } else { ORANGE });
                    }
                    let lost = t.body.is_none();
                    let err = t.error.is_some();
                    drop(t);
                    if lost || err {
                        ui.banner(if err { "A câmera parou: Esc e volte ao menu" } else { "Volte para a frente da câmera" }, screen_height() * 0.5, 36.0, ORANGE);
                    }
                }
                let (over, games) = match set.sport {
                    Sport::Padel => (if let Phase::Finished { team } = g.phase { Some(team) } else { None }, g.score.games),
                    Sport::Table => (if let tt::Phase::Finished { team } = tg.phase { Some(team) } else { None }, tg.games),
                };
                if paused || over.is_some() {
                    draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.1, 0.3, 0.5, 0.35));
                    let (w, h) = (620.0 * k, 250.0 * k);
                    let (x, y) = ((screen_width() - w) * 0.5, (screen_height() - h) * 0.5);
                    ui.panel(x, y, w, h);
                    let (title, c) = match over { Some(0) => ("Vitória!", GREEN), Some(_) => ("Fim de jogo", ORANGE), None => ("Pausa", BLUE) };
                    ui.text(title, x + w * 0.5, y + 84.0 * k, 60.0, 0.5, c);
                    ui.text(&format!("{} x {}", games[0], games[1]), x + w * 0.5, y + 136.0 * k, 40.0, 0.5, INK);
                    let s = match (over, &vis) {
                        (Some(_), Some(_)) => "Levante a raquete ou Enter: jogar de novo",
                        (Some(_), None) => "Enter: jogar de novo",
                        _ => "Enter: continuar",
                    };
                    ui.text(s, x + w * 0.5, y + 184.0 * k, 24.0, 0.5, INK);
                    ui.text("Backspace: menu", x + w * 0.5, y + 218.0 * k, 20.0, 0.5, SOFT);
                    raise_hold = if up && over.is_some() { raise_hold + dt } else { 0.0 };
                    if enter || raise_hold > 1.2 {
                        raise_hold = 0.0;
                        if over.is_some() {
                            g = Game::new(set.level, set.mode, set.games, set.right, false, set.singles, seed());
                            tg = new_table(&set, vis.is_some());
                        }
                        paused = false;
                    }
                    if is_key_pressed(KeyCode::Backspace) {
                        vis = None;
                        g = demo(Level::Normal, set.singles);
                        screen = Screen::Menu;
                    }
                }
            }
        }
        if stats {
            draw_stats(&ui, vis.as_ref(), &quality, &set);
        }
        if let Some((m, _)) = notice.as_ref().filter(|n| vision::now() < n.1) {
            ui.banner(m, 60.0 * u(), 18.0, INK);
        }
        if vis.as_ref().is_some_and(|v| v.shared.record.lock().unwrap().is_some()) {
            draw_circle(screen_width() * 0.5, 22.0 * u(), 9.0 * u(), RED);
        }
        // Tempo de CPU mais o tempo que a GPU fez o próximo quadro esperar.
        quality.update(work as f32, dt);
        let before = vision::now();
        next_frame().await;
        work = if a.vsync { before - t0 } else { vision::now() - t0 };
    }
}

fn render_world(q: &Quality, tgt: Option<RenderTarget>, mut draw: impl FnMut(bool, Option<RenderTarget>)) {
    let Some(t) = tgt else {
        clear_background(render::SKY);
        return draw(true, None);
    };
    set_camera(&Camera2D { render_target: Some(t.clone()), ..Default::default() });
    clear_background(render::SKY);
    draw(q.level < 2, Some(t.clone()));
    draw_texture_ex(&t.texture, 0.0, 0.0, WHITE, DrawTextureParams {
        dest_size: Some(vec2(screen_width(), screen_height())),
        flip_y: true,
        ..Default::default()
    });
}
