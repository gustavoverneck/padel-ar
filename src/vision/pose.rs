//! Pose do corpo com MoveNet Lightning (192x192), em Rust puro via `tract`.
//! Roda só na CPU, em um núcleo, e se autolimita para sobrar processador ao jogo.

use super::filter::OneEuro;
use super::{now, Body, Frame, Joint, Shared};
use macroquad::math::{vec2, Vec2};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tract_onnx::prelude::*;

const N: usize = 192;
static MODEL: &[u8] = include_bytes!("../../assets/movenet_lightning.onnx");

/// Recorte quadrado da imagem, em alturas de imagem.
#[derive(Clone, Copy)]
pub struct Crop {
    pub o: Vec2,
    pub side: f32,
}

pub struct PoseNet {
    run: Box<dyn Fn(Tensor) -> TractResult<Vec<f32>> + Send>,
    crop: Option<Crop>,
}

fn full(f: &Frame) -> Crop {
    let a = f.w as f32 / f.h as f32;
    let side = a.max(1.0);
    Crop { o: vec2((a - side) * 0.5, (1.0 - side) * 0.5), side }
}

impl PoseNet {
    pub fn new() -> TractResult<Self> {
        let model = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(MODEL))?
            .with_input_fact(0, i32::fact([1, N, N, 3]).into())?
            .into_optimized()?
            .into_runnable()?;
        Ok(PoseNet {
            run: Box::new(move |t| {
                let out = model.run(tvec!(t.into()))?;
                Ok(out[0].try_as_plain_ram()?.as_slice::<f32>()?.to_vec())
            }),
            crop: None,
        })
    }

    pub fn infer(&mut self, f: &Frame) -> TractResult<Option<Body>> {
        let c = self.crop.unwrap_or_else(|| full(f));
        let mut data = vec![0i32; N * N * 3];
        let k = c.side / N as f32 * f.h as f32;
        for y in 0..N {
            let sy = c.o.y * f.h as f32 + (y as f32 + 0.5) * k - 0.5;
            if sy < 0.0 || sy > (f.h - 1) as f32 {
                continue;
            }
            let (y0, fy) = (sy as usize, sy.fract());
            let y1 = (y0 + 1).min(f.h - 1);
            for x in 0..N {
                let sx = c.o.x * f.h as f32 + (x as f32 + 0.5) * k - 0.5;
                if sx < 0.0 || sx > (f.w - 1) as f32 {
                    continue;
                }
                let (x0, fx) = (sx as usize, sx.fract());
                let x1 = (x0 + 1).min(f.w - 1);
                for ch in 0..3 {
                    let g = |x: usize, y: usize| f.rgb[(y * f.w + x) * 3 + ch] as f32;
                    let a = g(x0, y0) * (1.0 - fx) + g(x1, y0) * fx;
                    let b = g(x0, y1) * (1.0 - fx) + g(x1, y1) * fx;
                    data[(y * N + x) * 3 + ch] = (a * (1.0 - fy) + b * fy) as i32;
                }
            }
        }
        let out = (self.run)(Tensor::from_shape(&[1, N, N, 3], &data)?)?;

        // A imagem está espelhada, então o que a rede chama de "esquerdo" é o direito.
        const SWAP: [usize; 17] = [0, 2, 1, 4, 3, 6, 5, 8, 7, 10, 9, 12, 11, 14, 13, 16, 15];
        let mut j = [Joint::default(); 17];
        for i in 0..17 {
            let o = &out[SWAP[i] * 3..];
            j[i] = Joint { p: c.o + vec2(o[1], o[0]) * c.side, conf: o[2], v: Vec2::ZERO };
        }
        let b = Body { j, t: f.t };
        if !b.upper_visible() {
            self.crop = None; // perdeu: volta a olhar a imagem inteira
            return Ok(None);
        }
        // Próximo recorte: em volta da pessoa, para ela ocupar mais pixels da rede.
        let mid = b.shoulders();
        let side = (b.scale() * 5.2).clamp(0.45, full(f).side);
        let want = Crop { o: vec2(mid.x - side * 0.5, mid.y - side * 0.42), side };
        self.crop = Some(match self.crop {
            Some(c) => Crop { o: c.o.lerp(want.o, 0.5), side: c.side + (want.side - c.side) * 0.3 },
            None => want,
        });
        Ok(Some(b))
    }
}

pub fn run(s: &Shared) -> TractResult<()> {
    let mut net = PoseNet::new()?;
    super::thread_priority(-1);
    // Braços quase sem filtro, porque atraso ali aparece muito; tronco mais estável.
    let mut filt: [OneEuro; 17] = std::array::from_fn(|i| {
        if (super::L_ELBOW..=super::R_WRIST).contains(&i) { OneEuro::new(2.6, 20.0) } else { OneEuro::new(1.6, 6.0) }
    });
    let mut prev: Option<Body> = None;
    let mut last_seen = 0.0;
    let mut prev_done = now();
    loop {
        let frame = {
            let mut g = s.pose_in.lock().unwrap();
            loop {
                if s.stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if let Some(f) = g.take() {
                    break f;
                }
                g = s.pose_cv.wait_timeout(g, Duration::from_millis(200)).unwrap().0;
            }
        };
        let t0 = now();
        let body = net.infer(&frame)?;
        let dt = now() - t0;
        let body = body.map(|mut b| {
            for i in 0..17 {
                if b.ok(i) {
                    b.j[i].p = filt[i].update(b.j[i].p, b.t);
                    if let Some(o) = prev.filter(|o| o.ok(i) && b.t > o.t && b.t - o.t < 0.25) {
                        let raw = (b.j[i].p - o.j[i].p) / (b.t - o.t) as f32;
                        b.j[i].v = o.j[i].v.lerp(raw, 0.6);
                    }
                } else {
                    filt[i].reset();
                }
            }
            b
        });
        prev = body;
        {
            let mut t = s.track.lock().unwrap();
            if body.is_some() {
                t.body = body;
                last_seen = frame.t;
            } else if frame.t - last_seen > 0.5 {
                t.body = None;
            }
            let done = now();
            t.stats.pose_ms += (dt as f32 * 1000.0 - t.stats.pose_ms) * 0.1;
            let hz = 1.0 / (done - prev_done).max(1e-3) as f32;
            t.stats.pose_hz += (hz - t.stats.pose_hz) * 0.1;
            prev_done = done;
        }
        // Até 60 Hz em PC rápido, e nunca mais de ~85% de um núcleo.
        let rest = (0.0155 - dt).max(dt * 0.18);
        std::thread::sleep(Duration::from_secs_f64(rest));
    }
}
