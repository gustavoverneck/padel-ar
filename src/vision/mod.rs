//! Visão computacional: câmera -> raquete (toda imagem) e pose (o mais rápido que der).
//!
//! Três threads, sem filas. Cada etapa sempre pega o dado MAIS RECENTE e descarta
//! o resto, para que um PC lento perca quadros em vez de acumular atraso:
//!
//!   câmera ──► decodifica + segue a cor da raquete (~1-4 ms, 30-60 Hz)
//!      └─────► pose MoveNet (10-30 Hz)                 ──► jogo lê `Track`

pub mod camera;
pub mod filter;
pub mod pose;
pub mod racket;

use macroquad::math::{vec2, Vec2};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;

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
}

#[derive(Clone, Copy, Debug)]
pub struct SwingEvent {
    /// Momento em que a câmera entregou o quadro do golpe.
    pub t: f64,
    /// Direção unitária, y para CIMA.
    pub dir: Vec2,
    /// Troncos por segundo.
    pub speed: f32,
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub cam_fps: f32,
    pub cam_desc: String,
    pub track_ms: f32,
    pub pose_ms: f32,
    pub pose_hz: f32,
}

#[derive(Default)]
pub struct Track {
    pub body: Option<Body>,
    pub racket: Option<RacketObs>,
    pub swings: VecDeque<SwingEvent>,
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
}

impl Default for Calib {
    fn default() -> Self {
        Calib { color: None, right_handed: true, center_x: 0.66, scale: 0.25, shirt: [235, 80, 60] }
    }
}

pub struct Shared {
    pub track: Mutex<Track>,
    pub calib: Mutex<Calib>,
    pub pose_in: Mutex<Option<Arc<Frame>>>,
    pub pose_cv: Condvar,
    pub stop: AtomicBool,
}

pub struct Vision {
    pub shared: Arc<Shared>,
    camera: std::thread::JoinHandle<()>,
}

pub enum Source {
    Camera(u32),
    /// Pasta com .jpg numerados: serve para testar sem câmera.
    Replay(std::path::PathBuf),
}

impl Vision {
    pub fn start(src: Source) -> Vision {
        let shared = Arc::new(Shared {
            track: Mutex::default(),
            calib: Mutex::default(),
            pose_in: Mutex::new(None),
            pose_cv: Condvar::new(),
            stop: AtomicBool::new(false),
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
        Vision { shared, camera }
    }
}

impl Drop for Vision {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.pose_cv.notify_all();
        // Espera a câmera ser liberada, mas não trava o jogo se o driver travou.
        let t = Instant::now();
        while !self.camera.is_finished() && t.elapsed().as_millis() < 800 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

/// Detecta o golpe pela velocidade da raquete. Dispara ainda na subida da
/// velocidade (dois quadros seguidos), sem esperar o movimento terminar.
#[derive(Default)]
pub struct SwingDetector {
    above: u8,
    armed: bool,
    last_fire: f64,
}

impl SwingDetector {
    pub const THRESHOLD: f32 = 4.2; // troncos/s, ~2 m/s

    pub fn update(&mut self, r: &RacketObs, scale: f32) -> Option<SwingEvent> {
        let speed = r.v.length() / scale.max(0.03);
        if speed < Self::THRESHOLD * 0.6 {
            self.armed = true;
        }
        if speed < Self::THRESHOLD {
            self.above = 0;
            return None;
        }
        self.above = self.above.saturating_add(1);
        if self.above >= 2 && self.armed && r.t - self.last_fire > 0.30 {
            self.armed = false;
            self.last_fire = r.t;
            let d = r.v.normalize_or_zero();
            return Some(SwingEvent { t: r.t, dir: vec2(d.x, -d.y), speed });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn obs(t: f64, vx: f32) -> RacketObs {
        RacketObs { p: vec2(0.5, 0.5), v: vec2(vx, 0.0), t, by_color: true }
    }
    #[test]
    fn um_golpe_gera_um_evento() {
        let mut d = SwingDetector::default();
        let mut n = 0;
        for i in 0..90 {
            let t = i as f64 / 60.0;
            let v = if (30..45).contains(&i) { 2.5 } else { 0.1 };
            n += d.update(&obs(t, v), 0.25).is_some() as i32;
        }
        assert_eq!(n, 1);
    }
    #[test]
    fn andar_nao_e_golpe() {
        let mut d = SwingDetector::default();
        assert!((0..60).all(|i| d.update(&obs(i as f64 / 60.0, 0.6), 0.25).is_none()));
    }
}
