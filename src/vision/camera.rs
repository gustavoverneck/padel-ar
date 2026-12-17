//! Captura com o formato de menor latência e mantém só o quadro mais novo.

use super::racket::RacketTracker;
use super::{now, Frame, Shared, Source, SwingDetector};
use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType, Resolution};
use nokhwa::Camera;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

/// Altura da imagem de trabalho. Pequena de propósito: basta para a raquete e a pose.
const H: usize = 240;

/// Menor = melhor. Taxa de quadros manda; depois resolução perto de 640x480;
/// por fim formatos sem compressão, que dispensam decodificar.
fn cost(f: &CameraFormat) -> i64 {
    let (w, h) = (f.resolution().width() as i64, f.resolution().height() as i64);
    let fps = f.frame_rate().min(60) as i64;
    let size = if h < 240 { 4000 } else { ((w * h) - 640 * 480).abs() / 1000 };
    let codec = match f.format() {
        FrameFormat::YUYV | FrameFormat::NV12 => 0,
        FrameFormat::MJPEG => 40,
        FrameFormat::GRAY => 1_000_000, // câmera infravermelha não vê cor
        _ => 500,
    };
    (60 - fps) * 120 + size + codec
}

#[allow(deprecated)] // set_camera_format: o formato exato é o que queremos
fn open(index: u32) -> Result<Camera, String> {
    let idx = CameraIndex::Index(index);
    let any = RequestedFormat::new::<RgbFormat>(RequestedFormatType::None);
    let mut cam = Camera::new(idx.clone(), any)
        .map_err(|e| format!("Não consegui abrir a câmera {index}: {e}"))?;
    let mut fmts = cam.compatible_camera_formats().unwrap_or_default();
    fmts.sort_by_key(cost);
    fmts.dedup();
    // Alguns drivers anunciam formatos que não funcionam; tenta os melhores em ordem.
    for f in fmts.iter().take(6) {
        if cam.set_camera_format(*f).is_ok() && cam.open_stream().is_ok() && cam.frame().is_ok() {
            return Ok(cam);
        }
        let _ = cam.stop_stream();
    }
    cam.open_stream().map_err(|e| format!("A câmera {index} não iniciou: {e}"))?;
    Ok(cam)
}

pub fn run(s: &Shared, src: Source) -> Result<(), String> {
    let mut p = Pipeline::default();
    match src {
        Source::Camera(i) => {
            let mut cam = open(i)?;
            let f = cam.camera_format();
            s.track.lock().unwrap().stats.cam_desc = format!(
                "{}x{} {} {} fps",
                f.resolution().width(), f.resolution().height(), f.format(), f.frame_rate()
            );
            let mut fails = 0;
            while !s.stop.load(Ordering::Relaxed) {
                match cam.frame() {
                    Ok(b) => {
                        let t = now();
                        fails = 0;
                        let r: Resolution = b.resolution();
                        if let Some(f) = shrink(b.source_frame_format(), b.buffer(), r.width() as usize, r.height() as usize, t) {
                            p.feed(s, f);
                        }
                    }
                    Err(e) => {
                        fails += 1;
                        if fails > 60 {
                            return Err(format!("A câmera parou de responder: {e}"));
                        }
                        std::thread::sleep(Duration::from_millis(15));
                    }
                }
            }
            let _ = cam.stop_stream();
        }
        Source::Replay(dir) => {
            let mut files: Vec<_> = std::fs::read_dir(&dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "jpg"))
                .collect();
            files.sort();
            if files.is_empty() {
                return Err("Nenhum .jpg na pasta de replay".into());
            }
            s.track.lock().unwrap().stats.cam_desc = "replay 30 fps".into();
            let mut next = now();
            for f in files.iter().cycle() {
                if s.stop.load(Ordering::Relaxed) {
                    break;
                }
                let b = std::fs::read(f).map_err(|e| e.to_string())?;
                if let Some(f) = shrink(FrameFormat::MJPEG, &b, 0, 0, now()) {
                    p.feed(s, f);
                }
                next += 1.0 / 30.0;
                std::thread::sleep(Duration::from_secs_f64((next - now()).max(0.0)));
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Pipeline {
    tracker: RacketTracker,
    swing: SwingDetector,
    prev_t: f64,
}

impl Pipeline {
    fn feed(&mut self, s: &Shared, f: Frame) {
        let f = Arc::new(f);
        // Entrega à pose sem esperar; se ela estiver ocupada, o quadro velho é trocado.
        *s.pose_in.lock().unwrap() = Some(f.clone());
        s.pose_cv.notify_one();

        let cal = *s.calib.lock().unwrap();
        let body = s.track.lock().unwrap().body;
        let r = self.tracker.update(&f, body.as_ref(), &cal);
        let fresh = r.filter(|r| r.t == f.t);
        let sw = fresh.and_then(|r| self.swing.update(&r, body.map_or(cal.scale, |b| b.scale())));

        let fps = 1.0 / (f.t - self.prev_t).max(1e-3) as f32;
        self.prev_t = f.t;
        let mut t = s.track.lock().unwrap();
        t.racket = r;
        if let Some(sw) = sw {
            t.swings.push_back(sw);
            while t.swings.len() > 4 {
                t.swings.pop_front();
            }
        }
        t.stats.cam_fps += (fps - t.stats.cam_fps) * 0.08;
        let ms = (now() - f.t) as f32 * 1000.0;
        t.stats.track_ms += (ms - t.stats.track_ms) * 0.1;
        t.frame = Some(f);
    }
}

#[inline]
fn yuv(y: i32, u: i32, v: i32) -> [u8; 3] {
    let (c, d, e) = ((y - 16) * 298, u - 128, v - 128);
    let k = |x: i32| ((x + 128) >> 8).clamp(0, 255) as u8;
    [k(c + 409 * e), k(c - 100 * d - 208 * e), k(c + 516 * d)]
}

/// Converte para RGB pequeno e espelhado num passo só.
pub fn shrink(fmt: FrameFormat, buf: &[u8], w: usize, h: usize, t: f64) -> Option<Frame> {
    let decoded;
    let (buf, w, h, fmt) = if fmt == FrameFormat::MJPEG {
        let opt = DecoderOptions::new_fast().jpeg_set_out_colorspace(ColorSpace::RGB);
        let mut d = JpegDecoder::new_with_options(ZCursor::new(buf), opt);
        decoded = d.decode().ok()?;
        let (w, h) = d.dimensions()?;
        (&decoded[..], w, h, FrameFormat::RAWRGB)
    } else {
        (buf, w, h, fmt)
    };
    let need = match fmt {
        FrameFormat::YUYV => w * h * 2,
        FrameFormat::NV12 => w * h * 3 / 2,
        FrameFormat::GRAY => w * h,
        _ => w * h * 3,
    };
    if w < 32 || h < 32 || buf.len() < need {
        return None;
    }
    let oh = H.min(h);
    let ow = (w * oh / h).max(16);
    let mut rgb = vec![0u8; ow * oh * 3];
    for y in 0..oh {
        let sy = y * h / oh;
        for x in 0..ow {
            let sx = x * w / ow;
            let c = match fmt {
                FrameFormat::YUYV => {
                    let i = (sy * w + (sx & !1)) * 2;
                    let l = (buf[i] as i32 + buf[i + 2] as i32) / 2;
                    yuv(l, buf[i + 1] as i32, buf[i + 3] as i32)
                }
                FrameFormat::NV12 => {
                    let i = w * h + (sy / 2) * w + (sx & !1);
                    yuv(buf[sy * w + sx] as i32, buf[i] as i32, buf[i + 1] as i32)
                }
                FrameFormat::GRAY => [buf[sy * w + sx]; 3],
                _ => {
                    // Média 2x2: reduz o ruído do sensor, que atrapalha a cor.
                    let (x1, y1) = ((sx + 1).min(w - 1), (sy + 1).min(h - 1));
                    let g = |k: usize| {
                        let s = buf[(sy * w + sx) * 3 + k] as u32 + buf[(sy * w + x1) * 3 + k] as u32
                            + buf[(y1 * w + sx) * 3 + k] as u32 + buf[(y1 * w + x1) * 3 + k] as u32;
                        (s / 4) as u8
                    };
                    if fmt == FrameFormat::RAWBGR { [g(2), g(1), g(0)] } else { [g(0), g(1), g(2)] }
                }
            };
            let o = (y * ow + (ow - 1 - x)) * 3;
            rgb[o..o + 3].copy_from_slice(&c);
        }
    }
    Some(Frame { w: ow, h: oh, rgb, t })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn yuyv_espelha_e_converte() {
        let (w, h) = (640, 480);
        let mut b = vec![0u8; w * h * 2];
        for y in 0..h {
            for x in (0..w).step_by(2) {
                // metade esquerda vermelha, direita cinza
                let (l, u, v) = if x < w / 2 { (81, 90, 240) } else { (126, 128, 128) };
                b[(y * w + x) * 2..(y * w + x) * 2 + 4].copy_from_slice(&[l, u, l, v]);
            }
        }
        let f = shrink(FrameFormat::YUYV, &b, w, h, 0.0).unwrap();
        assert_eq!((f.w, f.h), (320, 240));
        assert!(f.rgb[300 * 3] > 240 && f.rgb[300 * 3 + 1] < 15);
        assert!(f.rgb[10 * 3].abs_diff(f.rgb[10 * 3 + 2]) < 3);
    }
    #[test]
    fn quadro_truncado_nao_quebra() {
        assert!(shrink(FrameFormat::YUYV, &[0; 100], 640, 480, 0.0).is_none());
        assert!(shrink(FrameFormat::MJPEG, &[1, 2, 3], 640, 480, 0.0).is_none());
    }
    #[test]
    fn prefere_60fps_vga_sem_compressao() {
        let f = |w, h, c, r| CameraFormat::new(Resolution::new(w, h), c, r);
        let mut v = vec![
            f(1920, 1080, FrameFormat::MJPEG, 30),
            f(640, 480, FrameFormat::YUYV, 30),
            f(1280, 720, FrameFormat::MJPEG, 60),
            f(640, 480, FrameFormat::MJPEG, 30),
        ];
        v.sort_by_key(cost);
        assert_eq!(v[0].frame_rate(), 60);
        assert_eq!(v[1].format(), FrameFormat::YUYV);
    }
}
