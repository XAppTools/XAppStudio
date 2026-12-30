//! QuickTime video with independently decodable JPEG samples and millisecond timing.
//! Stream the media to disk. Only sample sizes and timestamps stay in memory.
use anyhow::{Context, Result};
use iced::widget::image::Handle;
use image::{ImageBuffer, Rgba, RgbaImage, codecs::jpeg::JpegEncoder, imageops};
use std::{
    io::{BufWriter, Seek, SeekFrom, Write},
    path::PathBuf,
    time::Instant,
};
use tokio::sync::mpsc;
use xapp_signer::tr;

pub(super) enum Packet {
    Image(Instant, Handle),
    Finish(Instant),
}

pub(super) struct Recording {
    pub started: Instant,
    sender: mpsc::Sender<Packet>,
}

impl Recording {
    pub fn new(now: Instant, first: Handle) -> (Self, mpsc::Receiver<Packet>) {
        // Keep one slot for Finish even when the encoder falls behind.
        let (sender, receiver) = mpsc::channel(3);
        let recording = Self {
            started: now,
            sender,
        };
        recording.frame(now, &first);
        (recording, receiver)
    }

    pub fn frame(&self, now: Instant, image: &Handle) {
        if self.sender.capacity() > 1 {
            // The receiver reports write errors through the completion event.
            let _ = self.sender.try_send(Packet::Image(now, image.clone()));
        }
    }

    pub fn finish(self, now: Instant) {
        let _ = self.sender.try_send(Packet::Finish(now));
    }
}

fn encode(image: &Handle, size: (u32, u32), jpeg: &mut Vec<u8>) -> Result<()> {
    let Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = image
    else {
        anyhow::bail!(tr!("Immagine non decodificata"));
    };
    let frame = ImageBuffer::<Rgba<u8>, _>::from_raw(*width, *height, &pixels[..])
        .context(tr!("Buffer video non valido"))?;
    jpeg.clear();
    let mut encoder = JpegEncoder::new_with_quality(jpeg, 85);
    if frame.dimensions() == size {
        encoder.encode_image(&frame)?;
    } else {
        // The movie keeps its original canvas when the phone rotates.
        let (w, h) = size;
        let scale = (w as f64 / *width as f64).min(h as f64 / *height as f64);
        let sw = ((*width as f64 * scale).round() as u32).clamp(1, w);
        let sh = ((*height as f64 * scale).round() as u32).clamp(1, h);
        let fitted = imageops::resize(&frame, sw, sh, imageops::FilterType::Triangle);
        let mut canvas = RgbaImage::new(w, h);
        imageops::replace(
            &mut canvas,
            &fitted,
            ((w - sw) / 2).into(),
            ((h - sh) / 2).into(),
        );
        encoder.encode_image(&canvas)?;
    }
    Ok(())
}

struct Sample {
    time: u32,
    bytes: u32,
}

pub(super) fn write(path: PathBuf, mut rx: mpsc::Receiver<Packet>) -> Result<PathBuf> {
    let mut temp = super::output_file(&path)?;
    let mut out = BufWriter::new(temp.as_file_mut());
    out.write_all(b"\0\0\0\x14ftypqt  \0\0\0\0qt  ")?;
    let mdat = out.stream_position()?;
    out.write_all(b"\0\0\0\x01mdat")?;
    out.write_all(&0_u64.to_be_bytes())?;
    let first_offset = mdat + 16;
    let mut samples = Vec::<Sample>::new();
    let mut jpeg = Vec::new();
    let mut start = None;
    let mut size = (0, 0);
    let duration = loop {
        let packet = rx
            .blocking_recv()
            .context(tr!("Registrazione interrotta"))?;
        let (now, image) = match packet {
            Packet::Image(t, image) => (t, image),
            Packet::Finish(t) => {
                let elapsed = t.duration_since(start.context(tr!("Registrazione interrotta"))?);
                let min = samples
                    .last()
                    .and_then(|s| s.time.checked_add(1))
                    .context(tr!("Registrazione interrotta"))?;
                break u32::try_from(elapsed.as_millis())?.max(min);
            }
        };
        if start.is_none() {
            let Handle::Rgba { width, height, .. } = &image else {
                anyhow::bail!(tr!("Immagine non decodificata"));
            };
            size = (*width, *height);
        }
        let time = u32::try_from(now.duration_since(*start.get_or_insert(now)).as_millis())?;
        if samples
            .last()
            .is_some_and(|last| time.saturating_sub(last.time) < 33)
        {
            continue;
        }
        encode(&image, size, &mut jpeg)?;
        out.write_all(&jpeg)?;
        samples.push(Sample {
            time,
            bytes: jpeg.len().try_into()?,
        });
    };
    let end = out.stream_position()?;
    out.seek(SeekFrom::Start(mdat + 8))?;
    out.write_all(&(end - mdat).to_be_bytes())?;
    out.seek(SeekFrom::Start(end))?;
    out.write_all(&metadata(size, duration, first_offset, &samples)?)?;
    out.flush()?;
    drop(out);
    temp.persist_noclobber(&path)?;
    Ok(path)
}

// QuickTime atoms start with a big-endian size including the eight-byte header.
#[derive(Default)]
struct Atoms(Vec<u8>);

impl Atoms {
    fn atom(&mut self, kind: &[u8; 4], body: impl FnOnce(&mut Self)) {
        let start = self.0.len();
        self.words(&[0]);
        self.0.extend_from_slice(kind);
        body(self);
        let len = (self.0.len() - start) as u32;
        self.0[start..start + 4].copy_from_slice(&len.to_be_bytes());
    }

    fn words(&mut self, words: &[u32]) {
        for word in words {
            self.0.extend_from_slice(&word.to_be_bytes());
        }
    }

    fn handler(&mut self, kind: &[u8; 8]) {
        self.atom(b"hdlr", |a| {
            a.words(&[0]);
            a.0.extend_from_slice(kind);
            a.words(&[0; 3]);
            a.0.push(0);
        });
    }
}

fn metadata((w, h): (u32, u32), duration: u32, first: u64, samples: &[Sample]) -> Result<Vec<u8>> {
    const MATRIX: [u32; 9] = [65536, 0, 0, 0, 65536, 0, 0, 0, 1 << 30];
    let count = u32::try_from(samples.len())?;
    let mut movie = Atoms::default();
    movie.atom(b"moov", |a| {
        a.atom(b"mvhd", |a| {
            a.words(&[0, 0, 0, 1000, duration, 65536, 0x01000000, 0, 0]);
            a.words(&MATRIX);
            a.words(&[0, 0, 0, 0, 0, 0, 2]);
        });
        a.atom(b"trak", |a| {
            a.atom(b"tkhd", |a| {
                a.words(&[7, 0, 0, 1, 0, duration, 0, 0, 0, 0]);
                a.words(&MATRIX);
                a.words(&[w << 16, h << 16]);
            });
            a.atom(b"mdia", |a| {
                a.atom(b"mdhd", |a| a.words(&[0, 0, 0, 1000, duration, 0]));
                a.handler(b"mhlrvide");
                a.atom(b"minf", |a| {
                    a.atom(b"vmhd", |a| a.words(&[1, 0, 0]));
                    a.handler(b"dhlralis");
                    a.atom(b"dinf", |a| {
                        a.atom(b"dref", |a| {
                            a.words(&[0, 1]);
                            a.atom(b"alis", |a| a.words(&[1]));
                        })
                    });
                    a.atom(b"stbl", |a| {
                        a.atom(b"stsd", |a| {
                            a.words(&[0, 1]);
                            a.atom(b"jpeg", |a| {
                                // Self-contained data, 72 dpi, 24-bit RGB, no palette.
                                a.words(&[0, 1, 0, 0, 0, 0, (w << 16) | h, 72 << 16, 72 << 16, 0]);
                                a.0.extend_from_slice(&1_u16.to_be_bytes());
                                a.words(&[0; 8]);
                                a.words(&[0x0018ffff]);
                            });
                        });
                        a.atom(b"stts", |a| {
                            a.words(&[0, count]);
                            for (i, s) in samples.iter().enumerate() {
                                let next = samples.get(i + 1).map_or(duration, |n| n.time);
                                a.words(&[1, next - s.time]);
                            }
                        });
                        // All frames are keyframes in one contiguous chunk.
                        a.atom(b"stsc", |a| a.words(&[0, 1, 1, count, 1]));
                        a.atom(b"stsz", |a| {
                            a.words(&[0, 0, count]);
                            for s in samples {
                                a.words(&[s.bytes]);
                            }
                        });
                        a.atom(b"co64", |a| {
                            a.words(&[0, 1]);
                            a.0.extend_from_slice(&first.to_be_bytes());
                        });
                    });
                });
            });
        });
    });
    Ok(movie.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn movie_keeps_timing_and_fits_rotation_when_queue_fills() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mirror.mov");
        let now = Instant::now();
        let first = Handle::from_rgba(64, 32, vec![255; 64 * 32 * 4]);
        let second = Handle::from_rgba(32, 64, vec![255; 64 * 32 * 4]);
        let (rec, rx) = Recording::new(now, first.clone());
        rec.frame(now + Duration::from_millis(250), &second);
        rec.frame(now + Duration::from_millis(500), &first);
        rec.finish(now + Duration::from_secs(2));
        write(path.clone(), rx).unwrap();
        let data = std::fs::read(&path).unwrap();
        let table = |name: &[u8; 4]| data.windows(4).rposition(|w| w == name).unwrap();
        let word = |p: usize| u32::from_be_bytes(data[p..p + 4].try_into().unwrap());
        assert_eq!(&data[4..12], b"ftypqt  ");
        let times = table(b"stts");
        assert_eq!(
            [word(times + 8), word(times + 16), word(times + 24)],
            [2, 250, 1750]
        );
        let sizes = table(b"stsz");
        let start = word(table(b"co64") + 16) as usize;
        let mid = start + word(sizes + 16) as usize;
        let end = mid + word(sizes + 20) as usize;
        assert_eq!(&data[end + 4..end + 8], b"moov");
        let decode = |bytes: &[u8]| image::load_from_memory(bytes).unwrap().to_rgb8();
        let original = decode(&data[start..mid]);
        let rotated = decode(&data[mid..end]);
        assert_eq!(original.dimensions(), (64, 32));
        assert_eq!(rotated.dimensions(), original.dimensions());
        assert!(original.get_pixel(0, 0)[0] > 240);
        assert!(rotated.get_pixel(0, 0)[0] < 10 && rotated.get_pixel(32, 16)[0] > 240);
        let (rec, rx) = Recording::new(now, first);
        rec.finish(now);
        assert!(write(path.clone(), rx).is_err());
        assert_eq!(std::fs::read(path).unwrap(), data);
    }
}
