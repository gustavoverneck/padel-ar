//! Visão computacional: câmera -> raquete (toda imagem) e pose (o mais rápido que der).
//!
//! Três threads, sem filas. Cada etapa sempre pega o dado MAIS RECENTE e descarta
//! o resto, para que um PC lento perca quadros em vez de acumular atraso:
//!
//!   câmera ──► decodifica + segue a cor da raquete (~1-4 ms, 30-60 Hz)
//!      └─────► pose MoveNet (10-30 Hz)                 ──► jogo lê `Track`

pub mod camera;
pub mod filter;
pub mod hand;
pub mod pose;
pub mod paddle;
pub mod racket;
pub mod reach;
pub mod record;
pub mod swing;
#[cfg(test)]
mod sim;
#[cfg(test)]
mod replay_check;

use macroquad::math::{vec2, Vec2};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;
pub use swing::SwingEvent;

/// Relógio único do programa, em segundos.
pub fn now() -> f64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Imagem RGB pequena e JÁ ESPELHADA (a direita do jogador fica à direita).
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
    pub t: f64,
}

// Índices das articulações (padrão COCO).
pub const NOSE: usize = 0;
pub const L_SHOULDER: usize = 5;
pub const R_SHOULDER: usize = 6;
pub const L_ELBOW: usize = 7;
pub const R_ELBOW: usize = 8;
pub const L_WRIST: usize = 9;
pub const R_WRIST: usize = 10;
pub const L_HIP: usize = 11;
pub const R_HIP: usize = 12;

#[derive(Clone, Copy, Default, Debug)]
pub struct Joint {
    /// Em alturas de imagem: y de 0 a 1, x de 0 a largura/altura.
    pub p: Vec2,
    pub conf: f32,
    /// Velocidade, em alturas de imagem por segundo.
    pub v: Vec2,
}

#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub j: [Joint; 17],
    pub t: f64,
}

impl Body {
    pub fn ok(&self, i: usize) -> bool {
        self.j[i].conf > 0.25
    }
    pub fn shoulders(&self) -> Vec2 {
        (self.j[L_SHOULDER].p + self.j[R_SHOULDER].p) * 0.5
    }
    /// Comprimento do tronco na imagem (cerca de meio metro na vida real).
    pub fn scale(&self) -> f32 {
        let sw = self.j[L_SHOULDER].p.distance(self.j[R_SHOULDER].p) * 1.35;
        if self.ok(L_HIP) && self.ok(R_HIP) {
            let hips = (self.j[L_HIP].p + self.j[R_HIP].p) * 0.5;
            // De lado os ombros "somem"; o tronco continua com o mesmo tamanho.
            self.shoulders().distance(hips).max(sw * 0.8).max(0.03)
        } else {
            sw.max(0.05)
        }
    }
    pub fn upper_visible(&self) -> bool {
        self.ok(L_SHOULDER) && self.ok(R_SHOULDER)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RacketObs {
    pub p: Vec2,
    /// alturas de imagem por segundo
    pub v: Vec2,
    pub t: f64,
    pub by_color: bool,
    pub shape: Option<racket::Shape>,
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub cam_fps: f32,
    pub cam_desc: String,
    pub track_ms: f32,
    pub pose_ms: f32,
    pub pose_hz: f32,
    pub hand_ms: f32,
    pub hand_hz: f32,
}

#[derive(Default)]
pub struct Track {
    pub body: Option<Body>,
    pub racket: Option<RacketObs>,
    pub swings: VecDeque<SwingEvent>,
    /// Golpe em andamento, com a força atualizada até o pico.
    pub swing_live: Option<SwingEvent>,
    /// Posições recentes da raquete, para casar com a pose, que é mais antiga.
    pub trail: VecDeque<(f64, Vec2)>,
    /// As mesmas medidas, completas (com a forma), para a raquete em 3D.
    pub paddle: VecDeque<RacketObs>,
    /// Mão em 3D (MediaPipe): a mais recente e as últimas, com o instante de captura.
    pub hand: Option<hand::HandObs>,
    pub hands: VecDeque<hand::HandObs>,
    pub frame: Option<Arc<Frame>>,
    pub stats: Stats,
    pub error: Option<String>,
}

#[derive(Clone, Copy)]
pub struct Calib {
    pub color: Option<racket::ColorModel>,
    pub right_handed: bool,
    pub center_x: f32,
    pub scale: f32,
    pub shirt: [u8; 3],
    /// Jogando com a mão (sem raquete).
    pub hand: bool,
}

impl Default for Calib {
    fn default() -> Self {
        Calib { color: None, right_handed: true, center_x: 0.66, scale: 0.25, shirt: [235, 80, 60], hand: false }
    }
}

pub struct Shared {
    pub track: Mutex<Track>,
    pub calib: Mutex<Calib>,
    pub pose_in: Mutex<Option<Arc<Frame>>>,
    pub pose_cv: Condvar,
    pub hand_in: Mutex<Option<Arc<Frame>>>,
    pub hand_cv: Condvar,
    pub stop: AtomicBool,
    pub record: Mutex<Option<record::Recorder>>,
}

pub struct Vision {
    pub shared: Arc<Shared>,
    camera: std::thread::JoinHandle<()>,
}

pub enum Source {
    Camera(u32),
    /// Pasta com .jpg numerados ou gravação feita com F9: testa sem câmera.
    Replay(std::path::PathBuf),
}

impl Vision {
    pub fn start(src: Source) -> Vision {
        let shared = Arc::new(Shared {
            track: Mutex::default(),
            calib: Mutex::default(),
            pose_in: Mutex::new(None),
            pose_cv: Condvar::new(),
            hand_in: Mutex::new(None),
            hand_cv: Condvar::new(),
            stop: AtomicBool::new(false),
            record: Mutex::new(None),
        });
        let s = shared.clone();
        let camera = std::thread::Builder::new()
            .name("camera".into())
            .spawn(move || {
                if let Err(e) = camera::run(&s, src) {
                    s.track.lock().unwrap().error = Some(e);
                }
            })
            .expect("thread da câmera");
        let s = shared.clone();
        std::thread::Builder::new()
            .name("pose".into())
            .spawn(move || {
                if let Err(e) = pose::run(&s) {
                    s.track.lock().unwrap().error = Some(format!("IA de pose: {e}"));
                }
            })
            .expect("thread da pose");
        let s = shared.clone();
        std::thread::Builder::new()
            .name("mao".into())
            .spawn(move || {
                if let Err(e) = hand::run(&s) {
                    s.track.lock().unwrap().error = Some(format!("IA da mão: {e}"));
                }
            })
            .expect("thread da mão");
        Vision { shared, camera }
    }
}

impl Drop for Vision {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.pose_cv.notify_all();
        self.shared.hand_cv.notify_all();
        // Espera a câmera ser liberada, mas não trava o jogo se o driver travou.
        let t = Instant::now();
        while !self.camera.is_finished() && t.elapsed().as_millis() < 800 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

/// Braços prontos para o boneco, em troncos a partir do meio dos ombros, y para CIMA.
#[derive(Clone, Copy, Default, Debug)]
pub struct Arms {
    pub racket: Option<Vec2>,
    /// (cotovelo, punho) do braço da raquete e do braço livre.
    pub main: Option<(Vec2, Vec2)>,
    pub free: Option<(Vec2, Vec2)>,
}

/// Leva tudo para o instante `now`. A cor da raquete é fresca, mas a pose tem uns
/// 50 ms: entre uma e outra o braço girou, então giramos punho e cotovelo junto.
pub fn arms_at(t: &Track, right_handed: bool, now: f64) -> Arms {
    let Some(b) = t.body else { return Arms::default() };
    let (sh, s) = (b.shoulders(), b.scale());
    let out = |p: Vec2| vec2(p.x - sh.x, sh.y - p.y) / s;
    let age = ((now - b.t) as f32).clamp(0.0, 0.10);
    let ahead = |i: usize| b.j[i].p + b.j[i].v * age * 0.8;
    let ids = |right: bool| if right { (R_SHOULDER, R_ELBOW, R_WRIST) } else { (L_SHOULDER, L_ELBOW, L_WRIST) };

    let (_, fe, fw) = ids(!right_handed);
    let free = (b.ok(fe) && b.ok(fw)).then(|| (out(ahead(fe)), out(ahead(fw))));

    let r = t.racket.filter(|r| now - r.t < 0.4);
    let r_now = r.map(|r| r.p + r.v * ((now - r.t) as f32 + 0.012).min(0.07) * 0.9);
    let (ms, me, mw) = ids(right_handed);
    let main = (b.ok(me) && b.ok(mw)).then(|| {
        let then = t.trail.iter().min_by(|x, y| (x.0 - b.t).abs().total_cmp(&(y.0 - b.t).abs()));
        match (r.filter(|r| r.by_color), r_now, then) {
            (Some(_), Some(rn), Some(&(tt, rt))) if (tt - b.t).abs() < 0.06 => {
                let o = b.j[ms].p;
                let turn = (rt - o).angle_between(rn - o);
                let rot = Vec2::from_angle(if turn.is_finite() { turn.clamp(-1.4, 1.4) } else { 0.0 });
                let w = rn + rot.rotate(b.j[mw].p - rt).clamp_length_max(s * 0.75);
                (out(o + rot.rotate(b.j[me].p - o)), out(w))
            }
            _ => (out(ahead(me)), out(ahead(mw))),
        }
    });
    Arms { racket: r_now.map(out), main, free }
}

/// Prioridade da thread atual: +1 para a câmera, -1 para a pose, que não pode
/// roubar tempo do jogo em PCs com poucos núcleos.
pub fn thread_priority(level: i32) {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        // SAFETY: o pseudo-identificador da thread atual é sempre válido.
        unsafe {
            SetThreadPriority(GetCurrentThread(), level);
        }
    }
    let _ = level;
}

/// Filtro One Euro: segura a tremedeira parada e quase não atrasa em movimento rápido.
#[derive(Clone, Copy, Debug, Default)]
pub struct OneEuro {
    x: Option<Vec2>,
    dx: Vec2,
    t: f64,
}

impl OneEuro {
    /// Corte mínimo (Hz) e quanto a velocidade abre o corte; ajustados na gravação de teste.
    const MIN_CUT: f32 = 2.0;
    const BETA: f32 = 2.0;
    pub fn reset(&mut self) {
        self.x = None;
    }
    pub fn update(&mut self, t: f64, p: Vec2) -> Vec2 {
        let a = |c: f32, dt: f32| {
            let r = std::f32::consts::TAU * c * dt;
            r / (r + 1.0)
        };
        let Some(x) = self.x.filter(|_| t - self.t < 0.3) else {
            self.x = Some(p);
            self.dx = Vec2::ZERO;
            self.t = t;
            return p;
        };
        let dt = ((t - self.t) as f32).max(1e-3);
        self.t = t;
        self.dx += ((p - x) / dt - self.dx) * a(1.0, dt);
        let y = x + (p - x) * a(Self::MIN_CUT + Self::BETA * self.dx.length(), dt);
        self.x = Some(y);
        y
    }
}
