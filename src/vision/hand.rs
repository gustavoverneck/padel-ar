//! Mão em 3D com o MediaPipe Hand Landmarker (21 pontos), em Rust puro via `tract`.
//!
//! Recorte girado em volta da mão (dedos para cima, como o modelo foi treinado). O
//! primeiro recorte vem do punho e do cotovelo da pose; depois, a própria mão do quadro
//! anterior diz onde recortar. Daí saem:
//! - o plano da palma (e da raquete na mão), com sentido: aberta ou fechada;
//! - a distância à câmera, pelo tamanho 3D da mão, que não muda quando ela gira;
//! - a posição do meio da palma.

use super::{now, Body, Frame, Shared, L_ELBOW, L_WRIST, R_ELBOW, R_WRIST};
use macroquad::math::{vec2, vec3, Vec2, Vec3};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tract_onnx::prelude::*;

const N: usize = 224;
static MODEL: &[u8] = include_bytes!("../../assets/hand_landmark.onnx");
static PALM: &[u8] = include_bytes!("../../assets/palm_detection.onnx");
const NP: usize = 192;
/// Média entre punho→base do dedo médio e base do indicador→base do mindinho (m).
pub const HAND_SIZE: f32 = 0.085;

/// Recorte em pixels da imagem; `up` aponta para os dedos (y para baixo).
#[derive(Clone, Copy, Debug)]
pub struct Roi {
    pub c: Vec2,
    pub size: f32,
    pub up: Vec2,
}

impl Roi {
    fn right(&self) -> Vec2 {
        vec2(-self.up.y, self.up.x)
    }
    /// Ponto do recorte de `n` pixels para a imagem.
    fn to_image(&self, u: f32, v: f32, n: usize) -> Vec2 {
        let k = self.size / n as f32;
        self.c + self.right() * ((u - n as f32 * 0.5) * k) - self.up * ((v - n as f32 * 0.5) * k)
    }
}

/// Recorte girado e redimensionado (bilinear) para `n`×`n`, em NCHW de 0 a 1.
fn crop(f: &Frame, roi: Roi, n: usize, data: &mut [f32]) {
    let k = roi.size / n as f32;
    let (r, d) = (roi.right() * k, -roi.up * k);
    let o = roi.c - (r + d) * (n as f32 * 0.5);
    let (w, h) = (f.w as isize, f.h as isize);
    let px = |x: isize, y: isize, c: usize| -> f32 {
        if x < 0 || y < 0 || x >= w || y >= h {
            return 0.0;
        }
        f.rgb[((y * w + x) * 3) as usize + c] as f32
    };
    for v in 0..n {
        for u in 0..n {
            let s = o + r * (u as f32 + 0.5) + d * (v as f32 + 0.5) - vec2(0.5, 0.5);
            let (x0, y0) = (s.x.floor(), s.y.floor());
            let (fx, fy) = (s.x - x0, s.y - y0);
            let (x0, y0) = (x0 as isize, y0 as isize);
            for c in 0..3 {
                let a = px(x0, y0, c) * (1.0 - fx) + px(x0 + 1, y0, c) * fx;
                let b = px(x0, y0 + 1, c) * (1.0 - fx) + px(x0 + 1, y0 + 1, c) * fx;
                data[c * n * n + v * n + u] = (a * (1.0 - fy) + b * fy) / 255.0;
            }
        }
    }
}

/// Detector de palma do MediaPipe: acha a mão quando ela se perdeu.
pub struct PalmNet {
    run: Box<dyn Fn(Tensor) -> TractResult<Vec<f32>> + Send>,
    data: Vec<f32>,
}

impl PalmNet {
    pub fn new() -> TractResult<Self> {
        let model = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(PALM))?
            .with_input_fact(0, f32::fact([1, 3, NP, NP]).into())?
            .into_optimized()?
            .into_runnable()?;
        Ok(PalmNet {
            run: Box::new(move |t| {
                // Saídas: confiança de cada âncora e caixas já decodificadas (0 a 1):
                // centro, largura, altura e 7 pontos da palma. Fica com a melhor.
                let out = model.run(tvec!(t.into()))?;
                let sc = out[0].try_as_plain_ram()?.as_slice::<f32>()?.to_vec();
                let bx = out[1].try_as_plain_ram()?.as_slice::<f32>()?;
                let (i, s) = sc.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, s)| (i, *s)).unwrap_or((0, 0.0));
                let b = &bx[i * 18..i * 18 + 18];
                Ok(vec![s, b[0], b[1], b[2].max(b[3]), b[4], b[5], b[8], b[9]])
            }),
            data: vec![0.0; 3 * NP * NP],
        })
    }

    /// Procura a palma dentro de `area` (quadrado em pixels, sem giro) e devolve o
    /// recorte para a mão inteira, como o MediaPipe: 2,6× a palma, deslocado para os dedos.
    pub fn find(&mut self, f: &Frame, area: Roi) -> TractResult<Option<(Roi, f32)>> {
        crop(f, area, NP, &mut self.data);
        let out = (self.run)(Tensor::from_shape(&[1, 3, NP, NP], &self.data)?)?;
        let best = Some(&out[..]);
        let Some(r) = best.filter(|r| r[0] > 0.5) else { return Ok(None) };
        let at = |x: f32, y: f32| area.to_image(x * NP as f32, y * NP as f32, NP);
        let (c, wrist, mid) = (at(r[1], r[2]), at(r[4], r[5]), at(r[6], r[7]));
        let size = r[3] * area.size;
        let up = (mid - wrist).normalize_or(vec2(0.0, -1.0));
        Ok(Some((Roi { c: c + up * (0.5 * size), size: size * 2.6, up }, r[0])))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HandObs {
    pub t: f64,
    /// x, y em alturas de imagem (imagem espelhada); z na mesma escala, menor = mais
    /// perto da câmera, com o punho em zero.
    pub pts: [Vec3; 21],
    pub score: f32,
}

impl HandObs {
    pub fn palm(&self) -> Vec2 {
        let s = [0, 5, 9, 13, 17].iter().map(|&i| self.pts[i].truncate()).fold(Vec2::ZERO, |a, b| a + b);
        s / 5.0
    }

    /// Normal da palma no espaço da câmera (x direita, y cima, z para a câmera),
    /// virada para a câmera: é a face que bate na bola.
    pub fn normal(&self) -> Vec3 {
        let cam = |p: Vec3| vec3(p.x, -p.y, -p.z);
        let a = cam(self.pts[5] - self.pts[0]);
        let b = cam(self.pts[17] - self.pts[0]);
        let n = a.cross(b).normalize_or(Vec3::Z);
        if n.z < 0.0 { -n } else { n }
    }

    /// Tamanho 3D da mão, em alturas de imagem: não muda quando a mão gira.
    pub fn size(&self) -> f32 {
        let l1 = (self.pts[9] - self.pts[0]).length();
        let l2 = (self.pts[17] - self.pts[5]).length();
        (l1 + l2) * 0.5
    }
}

pub struct HandNet {
    run: Box<dyn Fn(Tensor) -> TractResult<(Vec<f32>, f32)> + Send>,
    data: Vec<f32>,
}

impl HandNet {
    pub fn new() -> TractResult<Self> {
        let model = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(MODEL))?
            .with_input_fact(0, f32::fact([1, 3, N, N]).into())?
            .into_optimized()?
            .into_runnable()?;
        Ok(HandNet {
            run: Box::new(move |t| {
                let out = model.run(tvec!(t.into()))?;
                let xyz = out[0].try_as_plain_ram()?.as_slice::<f32>()?.to_vec();
                let score = out[1].try_as_plain_ram()?.as_slice::<f32>()?[0];
                Ok((xyz, score))
            }),
            data: vec![0.0; 3 * N * N],
        })
    }

    pub fn infer(&mut self, f: &Frame, roi: Roi, t: f64) -> TractResult<HandObs> {
        let k = roi.size / N as f32;
        crop(f, roi, N, &mut self.data);
        let (xyz, score) = (self.run)(Tensor::from_shape(&[1, 3, N, N], &self.data)?)?;
        let hh = f.h as f32;
        let mut pts = [Vec3::ZERO; 21];
        for i in 0..21 {
            let p = roi.to_image(xyz[i * 3], xyz[i * 3 + 1], N) / hh;
            pts[i] = vec3(p.x, p.y, xyz[i * 3 + 2] * k / hh);
        }
        Ok(HandObs { t, pts, score })
    }
}

/// Próximo recorte a partir da mão encontrada (em pixels da imagem `h` de altura).
pub fn roi_from_hand(o: &HandObs, h: f32) -> Roi {
    let pts: Vec<Vec2> = o.pts.iter().map(|p| p.truncate() * h).collect();
    let up = (pts[9] - pts[0]).normalize_or(vec2(0.0, -1.0));
    let right = vec2(-up.y, up.x);
    let (mut lo, mut hi) = (vec2(f32::MAX, f32::MAX), vec2(f32::MIN, f32::MIN));
    // Como o MediaPipe: palma e base dos dedos, sem as pontas (que mudam muito).
    for &i in &[0, 1, 2, 3, 5, 6, 9, 10, 13, 14, 17, 18] {
        let p = pts[i];
        let q = vec2(p.dot(right), p.dot(up));
        lo = lo.min(q);
        hi = hi.max(q);
    }
    let mid = (lo + hi) * 0.5;
    let size = (hi - lo).max_element() * 2.0;
    Roi { c: right * mid.x + up * mid.y + up * (0.1 * size), size, up }
}

/// Primeiro recorte: a mão continua o antebraço.
pub fn roi_from_body(b: &Body, right: bool, h: f32) -> Option<Roi> {
    let (e, w) = if right { (R_ELBOW, R_WRIST) } else { (L_ELBOW, L_WRIST) };
    if !(b.ok(e) && b.ok(w)) {
        return None;
    }
    let (wp, ep) = (b.j[w].p * h, b.j[e].p * h);
    let l = wp.distance(ep).max(b.scale() * h * 0.3);
    let up = (wp - ep).normalize_or(vec2(0.0, -1.0));
    Some(Roi { c: wp + up * (l * 0.5), size: (l * 1.7).max(b.scale() * h * 0.5), up })
}

pub fn run(s: &Shared) -> TractResult<()> {
    let mut net = HandNet::new()?;
    let mut palm = PalmNet::new()?;
    let mut last: Option<HandObs> = None;
    let mut misses = 0u32;
    let mut prev_done = now();
    loop {
        let frame: Arc<Frame> = {
            let mut g = s.hand_in.lock().unwrap();
            loop {
                if s.stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if let Some(f) = g.take() {
                    break f;
                }
                g = s.hand_cv.wait_timeout(g, Duration::from_millis(200)).unwrap().0;
            }
        };
        let (body, right) = (s.track.lock().unwrap().body, s.calib.lock().unwrap().right_handed);
        let h = frame.h as f32;
        let t0 = now();
        let tracked = last.filter(|l| frame.t - l.t < 0.25).map(|l| roi_from_hand(&l, h));
        let from_body = body.and_then(|b| roi_from_body(&b, right, h));
        let mut found = None;
        if let Some(roi) = tracked.or(from_body) {
            let o = net.infer(&frame, roi, frame.t)?;
            found = (o.score > 0.5).then_some(o);
        }
        // Perdeu: procura a palma em volta do punho ou, sem corpo, na imagem toda
        // (esta só de vez em quando, porque é mais cara).
        if found.is_none() {
            misses += 1;
            let area = match from_body {
                Some(r) => Some(Roi { c: r.c, size: r.size * 2.2, up: vec2(0.0, -1.0) }),
                None if misses % 4 == 1 => {
                    let side = frame.w.max(frame.h) as f32;
                    Some(Roi { c: vec2(frame.w as f32, frame.h as f32) * 0.5, size: side, up: vec2(0.0, -1.0) })
                }
                None => None,
            };
            if let Some(area) = area {
                if let Some((roi, _)) = palm.find(&frame, area)? {
                    let o = net.infer(&frame, roi, frame.t)?;
                    found = (o.score > 0.5).then_some(o);
                }
            }
        }
        // A mão tem de estar no braço que joga: a outra (no teclado, no rosto) não serve.
        if let (Some(o), Some(b)) = (found, body) {
            let w = if right { R_WRIST } else { L_WRIST };
            if b.ok(w) && o.pts[0].truncate().distance(b.j[w].p) > b.scale() * 0.7 {
                found = None;
            }
        }
        if found.is_some() {
            misses = 0;
        }
        let dt = now() - t0;
        last = found;
        {
            let mut t = s.track.lock().unwrap();
            if let Some(o) = last {
                t.hand = Some(o);
                t.hands.push_back(o);
                while t.hands.len() > 30 {
                    t.hands.pop_front();
                }
            } else if t.hand.is_some_and(|h| frame.t - h.t > 0.3) {
                t.hand = None;
            }
            let done = now();
            t.stats.hand_ms += (dt as f32 * 1000.0 - t.stats.hand_ms) * 0.1;
            t.stats.hand_hz += (1.0 / (done - prev_done).max(1e-3) as f32 - t.stats.hand_hz) * 0.1;
            prev_done = done;
        }
        // No máximo ~60 Hz, e sem tomar um núcleo inteiro.
        std::thread::sleep(Duration::from_secs_f64((0.0155 - dt).max(dt * 0.15)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sem pista nenhuma, o detector de palma acha a mão na imagem inteira.
    #[test]
    fn acha_a_palma_sozinho() {
        let jpg = std::fs::read("tests/data/hand.jpg").unwrap();
        let mut d = zune_jpeg::JpegDecoder::new_with_options(
            zune_jpeg::zune_core::bytestream::ZCursor::new(&jpg[..]),
            zune_jpeg::zune_core::options::DecoderOptions::new_fast()
                .jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGB),
        );
        let rgb = d.decode().unwrap();
        let (w, h) = d.dimensions().unwrap();
        let f = Frame { w, h, rgb, t: 0.0 };
        let mut palm = PalmNet::new().unwrap();
        let area = Roi { c: vec2(w as f32, h as f32) * 0.5, size: w.max(h) as f32, up: vec2(0.0, -1.0) };
        let t0 = std::time::Instant::now();
        let (roi, sc) = palm.find(&f, area).unwrap().expect("achou a palma");
        println!("palma: confiança {sc:.2}, recorte {roi:?}, {:?}", t0.elapsed());
        let o = HandNet::new().unwrap().infer(&f, roi, 0.0).unwrap();
        let wrist = o.pts[0].truncate() * h as f32;
        println!("mão a partir da palma: confiança {:.3}, punho {wrist:?}", o.score);
        assert!(o.score > 0.95 && wrist.distance(vec2(81.0, 254.9)) < 12.0);
    }

    /// Mesma imagem e mesmo recorte do MediaPipe original (onnxruntime em Python):
    /// os 21 pontos têm de bater.
    #[test]
    fn bate_com_o_mediapipe() {
        let jpg = std::fs::read("tests/data/hand.jpg").unwrap();
        let mut d = zune_jpeg::JpegDecoder::new_with_options(
            zune_jpeg::zune_core::bytestream::ZCursor::new(&jpg[..]),
            zune_jpeg::zune_core::options::DecoderOptions::new_fast()
                .jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGB),
        );
        let rgb = d.decode().unwrap();
        let (w, h) = d.dimensions().unwrap();
        let f = Frame { w, h, rgb, t: 0.0 };
        let mut net = HandNet::new().unwrap();
        let roi = Roi { c: vec2(200.0, 230.0), size: 330.0, up: vec2(1.0, 0.0) };
        let t0 = std::time::Instant::now();
        let o = net.infer(&f, roi, 0.0).unwrap();
        println!("mão: confiança {:.3}, {:?}", o.score, t0.elapsed());
        const REF: [[f32; 2]; 21] = [
            [81.0, 254.9], [90.4, 209.0], [126.8, 172.3], [159.8, 146.0], [178.6, 121.7], [183.8, 207.0], [234.6, 187.6],
            [265.0, 176.7], [292.5, 168.2], [188.6, 240.0], [248.4, 231.2], [286.7, 224.8], [319.5, 219.8], [183.1, 270.7],
            [237.6, 277.1], [274.1, 280.4], [306.2, 281.5], [169.3, 298.6], [210.7, 309.8], [236.8, 315.3], [262.0, 317.9],
        ];
        let worst = (0..21).map(|i| (o.pts[i].truncate() * h as f32).distance(Vec2::from(REF[i]))).fold(0.0, f32::max);
        println!("maior diferença para o MediaPipe: {worst:.2} px");
        assert!(o.score > 0.95 && worst < 3.0);
        // O recorte seguinte, feito a partir da própria mão, acha a mesma mão.
        let o2 = net.infer(&f, roi_from_hand(&o, h as f32), 0.03).unwrap();
        let drift = (0..21).map(|i| (o2.pts[i] - o.pts[i]).truncate().length() * h as f32).fold(0.0, f32::max);
        println!("acompanhamento: confiança {:.3}, deslocamento {drift:.1} px", o2.score);
        assert!(o2.score > 0.95 && drift < 8.0);
        let t0 = std::time::Instant::now();
        for _ in 0..10 {
            net.infer(&f, roi, 0.0).unwrap();
        }
        println!("tempo por mão (aquecido, um núcleo): {:?}", t0.elapsed() / 10);
        let n = o.normal();
        println!("normal da palma {n:.2}, tamanho {:.3}", o.size());
        assert!(n.z > 0.0);
    }
}
