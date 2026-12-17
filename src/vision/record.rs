//! Gravação curta para diagnóstico (tecla F9). Só existe quando o jogador pede,
//! fica no PC dele e serve para repetir os mesmos golpes com `--replay`.

use super::Frame;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"PADELR01";
pub const SECONDS: f64 = 20.0;

pub struct Recorder {
    out: BufWriter<File>,
    pub path: PathBuf,
    t0: Option<f64>,
}

impl Recorder {
    pub fn create() -> std::io::Result<Recorder> {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let path = std::env::current_dir()?.join(format!("padel-gravacao-{stamp}.prec"));
        Self::at(path)
    }
    fn at(path: PathBuf) -> std::io::Result<Recorder> {
        let mut out = BufWriter::new(File::create(&path)?);
        out.write_all(MAGIC)?;
        Ok(Recorder { out, path, t0: None })
    }
    /// Devolve false quando a gravação terminou.
    pub fn push(&mut self, f: &Frame) -> std::io::Result<bool> {
        let t = f.t - *self.t0.get_or_insert(f.t);
        if t > SECONDS {
            self.out.flush()?;
            return Ok(false);
        }
        // Desfaz o espelho, para o arquivo entrar pelo mesmo caminho da câmera.
        let mut raw = Vec::with_capacity(f.rgb.len());
        for row in f.rgb.chunks_exact(f.w * 3) {
            raw.extend(row.chunks_exact(3).rev().flatten());
        }
        let mut jpg = Vec::with_capacity(24_000);
        jpeg_encoder::Encoder::new(&mut jpg, 90)
            .encode(&raw, f.w as u16, f.h as u16, jpeg_encoder::ColorType::Rgb)
            .map_err(std::io::Error::other)?;
        self.out.write_all(&t.to_le_bytes())?;
        self.out.write_all(&(jpg.len() as u32).to_le_bytes())?;
        self.out.write_all(&jpg)?;
        Ok(true)
    }
}

/// Lê uma gravação, ou uma pasta de .jpg a 30 fps: (instante, jpeg).
pub fn load(path: &Path) -> Result<Vec<(f64, Vec<u8>)>, String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut v = vec![];
    if path.is_dir() {
        let mut files: Vec<_> = std::fs::read_dir(path).map_err(err)?.filter_map(|e| Some(e.ok()?.path())).collect();
        files.retain(|p| p.extension().is_some_and(|x| x == "jpg"));
        files.sort();
        for (i, f) in files.iter().enumerate() {
            v.push((i as f64 / 30.0, std::fs::read(f).map_err(err)?));
        }
    } else {
        let mut data = vec![];
        File::open(path).and_then(|mut f| f.read_to_end(&mut data)).map_err(err)?;
        let mut d = data.strip_prefix(MAGIC).ok_or("Este arquivo não é uma gravação do Padel AR")?;
        while d.len() >= 12 {
            let t = f64::from_le_bytes(d[..8].try_into().unwrap());
            let n = u32::from_le_bytes(d[8..12].try_into().unwrap()) as usize;
            let Some(j) = d.get(12..12 + n) else { break }; // gravação cortada no fim
            v.push((t, j.to_vec()));
            d = &d[12 + n..];
        }
    }
    if v.is_empty() { Err("Não há imagens para repetir".into()) } else { Ok(v) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grava_e_le_de_volta() {
        let p = std::env::temp_dir().join("padel-teste.prec");
        let mut r = Recorder::at(p.clone()).unwrap();
        let mut rgb = vec![90u8; 320 * 240 * 3];
        rgb.chunks_exact_mut(3).enumerate().filter(|(i, _)| i % 320 < 60).for_each(|(_, c)| c.copy_from_slice(&[200, 30, 30]));
        for i in 0..5 {
            assert!(r.push(&Frame { w: 320, h: 240, rgb: rgb.clone(), t: 7.0 + i as f64 / 30.0 }).unwrap());
        }
        assert!(!r.push(&Frame { w: 320, h: 240, rgb, t: 90.0 }).unwrap());
        let v = load(&p).unwrap();
        assert_eq!(v.len(), 5);
        assert!((v[3].0 - 0.1).abs() < 1e-6);
        let f = crate::vision::camera::shrink(nokhwa::utils::FrameFormat::MJPEG, &v[0].1, 0, 0, 0.0).unwrap();
        assert!(f.rgb[20 * 3] > 180 && f.rgb[300 * 3] < 110, "lado da raquete trocou");
        let _ = std::fs::remove_file(p);
    }
}
