use super::{Msg, Phone};
use futures::SinkExt;
use iced::{Task, widget::image::Handle};
use std::collections::HashMap;
use uuid::Uuid;
use xapp_signer::commands::device::debug::files::{self, Access, Entry, Transfer};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CopyAction {
    Files,
    Folders,
    Export,
}
impl std::fmt::Display for CopyAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Files => xapp_signer::tr!("File…"),
            Self::Folders => xapp_signer::tr!("Cartelle…"),
            Self::Export => xapp_signer::tr!("Esporta"),
        })
    }
}

fn thumbnail(bytes: Vec<u8>) -> anyhow::Result<Handle> {
    use image::ImageDecoder;
    const WIDTH: u32 = 224;
    const HEIGHT: u32 = 160;
    const MAX_ALLOC: u64 = 192 * 1024 * 1024;
    // AFC can return a nested image whose format differs from the folder extension.
    if bytes.get(4..8) == Some(b"ftyp") {
        let options = heifer::PreviewOptions::new(WIDTH, HEIGHT)
            .with_max_canvas_pixels(10000 * 10000)
            .with_decode_options(
                heifer::Options::new()
                    .with_max_memory_bytes(MAX_ALLOC)
                    .with_max_threads(1),
            );
        let rgba = heifer::decode_preview_rgba8(&bytes, &options)?;
        return Ok(Handle::from_rgba(rgba.width, rgba.height, rgba.data));
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(10000);
    limits.max_image_height = Some(10000);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut small = image::DynamicImage::from_decoder(decoder)?.thumbnail(WIDTH, HEIGHT);
    small.apply_orientation(orientation);
    let rgba = small.into_rgba8();
    Ok(Handle::from_rgba(
        rgba.width(),
        rgba.height(),
        rgba.into_raw(),
    ))
}
#[derive(Clone)]
pub enum Event {
    Preview(bool),
    Image(Uuid, usize, Result<Handle, String>),
    PreviewError(Uuid, String),
    Open(String),
    Back,
    Forward,
    Select(usize),
    Filter(String),
    Copy(CopyAction),
    Copied(Uuid, Option<Result<(), String>>),
    Loaded(Uuid, String, Result<(Access, Vec<Entry>), String>),
}
pub struct Browser {
    pub phone: Phone,
    pub access: Option<Access>,
    pub path: String,
    pub entries: Vec<Entry>,
    pub selected: Option<usize>,
    pub filter: String,
    pub preview: bool,
    pub images: HashMap<usize, Result<Handle, String>>,
    previews: Option<(Uuid, iced::task::Handle)>,
    pub issue: Option<String>,
    pub status: Option<String>,
    pub pending: Option<Uuid>,
    pub copying: bool,
    back: Vec<String>,
    forward: Vec<String>,
    direction: i8,
}
impl Browser {
    pub fn new(phone: Phone) -> Self {
        Self {
            phone,
            path: "/".into(),
            access: None,
            entries: vec![],
            selected: None,
            filter: String::new(),
            preview: false,
            images: HashMap::new(),
            previews: None,
            issue: None,
            status: None,
            pending: None,
            copying: false,
            back: vec![],
            forward: vec![],
            direction: 0,
        }
    }
    pub fn load(&mut self, path: String) -> Task<Msg> {
        self.previews = None;
        let id = Uuid::new_v4();
        self.pending = Some(id);
        self.issue = None;
        let udid = self.phone.0.clone();
        let access = self.access;
        Task::perform(
            async move {
                let result = files::list(udid, access, &path)
                    .await
                    .map_err(|e| format!("{path} · {e:#}"));
                Event::Loaded(id, path, result)
            },
            Msg::FileEvent,
        )
    }
    pub fn filtered(&self) -> Vec<(usize, &Entry)> {
        let query = self.filter.to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| query.is_empty() || e.name.to_lowercase().contains(&query))
            .collect()
    }
    fn refresh_previews(&mut self) -> Task<Msg> {
        self.previews = None;
        self.images.clear();
        let Some(access) = self.access.filter(|_| self.preview) else {
            return Task::none();
        };
        let items: Vec<_> = self
            .filtered()
            .into_iter()
            .filter(|(_, e)| e.previewable())
            .map(|(i, e)| (i, e.name.clone()))
            .collect();
        if items.is_empty() {
            return Task::none();
        }
        let id = Uuid::new_v4();
        let udid = self.phone.0.clone();
        let dir = self.path.clone();
        let stream = iced::stream::channel(2, async move |mut tx| {
            let mut reader = match files::PreviewReader::open(udid, access, dir).await {
                Ok(reader) => reader,
                Err(e) => {
                    let _ = tx
                        .send(Event::PreviewError(
                            id,
                            xapp_signer::tr!("Anteprime non disponibili: {e:#}",),
                        ))
                        .await;
                    return;
                }
            };
            for (i, name) in items {
                let result = match reader.read(&name).await {
                    Ok(bytes) => {
                        match tokio::task::spawn_blocking(move || thumbnail(bytes)).await {
                            Ok(decoded) => decoded.map_err(|e| e.to_string()),
                            Err(e) => Err(e.to_string()),
                        }
                    }
                    Err(e) => Err(format!("{e:#}")),
                };
                if tx.send(Event::Image(id, i, result)).await.is_err() {
                    break;
                }
            }
        });
        let (task, handle) = Task::run(stream, Msg::FileEvent).abortable();
        self.previews = Some((id, handle.abort_on_drop()));
        task
    }
    fn copy(&mut self, action: CopyAction, access: Access) -> Task<Msg> {
        let id = Uuid::new_v4();
        let name = self
            .selected
            .and_then(|i| self.entries.get(i))
            .filter(|e| e.transferable())
            .map(|e| e.name.clone());
        self.copying = true;
        self.pending = Some(id);
        self.issue = None;
        self.status = None;
        let path = self.path.clone();
        let udid = self.phone.0.clone();
        Task::perform(
            async move {
                let picker = rfd::AsyncFileDialog::new();
                let op = match action {
                    CopyAction::Export => match name {
                        Some(name) => picker
                            .set_title(xapp_signer::tr!("Scegli dove esportare"))
                            .pick_folder()
                            .await
                            .map(|p| Transfer::Export(name, p.path().to_owned())),
                        None => None,
                    },
                    CopyAction::Files | CopyAction::Folders => {
                        let picked = match action {
                            CopyAction::Files => {
                                picker
                                    .set_title(xapp_signer::tr!("Importa file su iPhone"))
                                    .pick_files()
                                    .await
                            }
                            _ => {
                                picker
                                    .set_title(xapp_signer::tr!("Importa cartelle su iPhone"))
                                    .pick_folders()
                                    .await
                            }
                        };
                        picked.map(|items| {
                            Transfer::Import(
                                items.into_iter().map(|p| p.path().to_owned()).collect(),
                            )
                        })
                    }
                };
                let Some(op) = op else {
                    return Event::Copied(id, None);
                };
                Event::Copied(
                    id,
                    Some(files::transfer(udid, access, &path, op).await.map_err(|e| {
                        xapp_signer::tr!(
                            "Copia interrotta. Verifica gli elementi già copiati. {e:#}",
                        )
                    })),
                )
            },
            Msg::FileEvent,
        )
    }
    pub fn update(&mut self, event: Event) -> Task<Msg> {
        match event {
            Event::Image(id, index, handle)
                if self.previews.as_ref().is_some_and(|p| p.0 == id) =>
            {
                self.images.insert(index, handle);
            }
            Event::PreviewError(id, error) if self.previews.as_ref().is_some_and(|p| p.0 == id) => {
                self.issue = Some(error);
            }
            Event::Loaded(id, path, result) if self.pending == Some(id) => {
                self.pending = None;
                match result {
                    Ok((access, mut entries)) => {
                        if self.path != path {
                            let old = std::mem::replace(&mut self.path, path);
                            match self.direction {
                                -1 => {
                                    self.back.pop();
                                    self.forward.push(old);
                                }
                                1 => {
                                    self.forward.pop();
                                    self.back.push(old);
                                }
                                _ => {
                                    self.back.push(old);
                                    self.forward.clear();
                                }
                            }
                            self.filter.clear();
                        }
                        self.access = Some(access);
                        entries.retain(|entry| {
                            entry.folder()
                                || !entry
                                    .name
                                    .rsplit_once('.')
                                    .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("aae"))
                        });
                        self.entries = entries;
                        self.selected = None;
                    }
                    Err(e) => self.issue = Some(e),
                }
                self.direction = 0;
                return self.refresh_previews();
            }
            Event::Copied(id, result) if self.pending == Some(id) => {
                self.pending = None;
                self.copying = false;
                match result {
                    Some(Ok(())) => {
                        self.status = Some(xapp_signer::tr!("Copia completata").into());
                        return self.load(self.path.clone());
                    }
                    Some(Err(e)) => self.issue = Some(e),
                    None => {}
                }
            }
            _ if self.pending.is_some() => {}
            Event::Preview(value) if value != self.preview => {
                self.preview = value;
                return self.refresh_previews();
            }
            Event::Open(path) => {
                self.status = None;
                return self.load(path);
            }
            Event::Back | Event::Forward => {
                let back = matches!(event, Event::Back);
                if let Some(path) = if back {
                    self.back.last()
                } else {
                    self.forward.last()
                } {
                    self.direction = if back { -1 } else { 1 };
                    self.status = None;
                    return self.load(path.clone());
                }
            }
            Event::Filter(value) => {
                self.filter = value;
                self.selected = None;
                return self.refresh_previews();
            }
            Event::Select(i) if i < self.entries.len() => {
                self.selected = (self.selected != Some(i)).then_some(i);
            }
            Event::Copy(action) => {
                if let Some(access) = self.access {
                    return self.copy(action, access);
                }
            }
            _ => {}
        }
        Task::none()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_switch_preserves_selection_and_rejects_late_images() {
        let mut b = Browser::new(Phone("usb-a".into()));
        b.entries.push(Entry {
            name: "note".into(),
            info: Err("USB".into()),
        });
        let _ = b.update(Event::Select(0));
        let _ = b.update(Event::Preview(true));
        assert!(b.preview && b.selected == Some(0));
        let _ = b.update(Event::Preview(false));
        let _ = b.update(Event::Image(
            Uuid::new_v4(),
            0,
            Ok(Handle::from_rgba(1, 1, vec![0; 4])),
        ));
        assert!(!b.preview && b.images.is_empty() && b.selected == Some(0));
    }
    #[test]
    fn heic_preview_preserves_aspect_ratio_and_color() {
        let pixels = [230, 20, 10, 255].repeat(640 * 320);
        let bytes = heifer::encode_rgba8(640, 320, &pixels, &Default::default()).unwrap();
        assert!(thumbnail(bytes[..16].to_vec()).is_err());
        let Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = thumbnail(bytes).unwrap()
        else {
            panic!("expected decoded RGBA pixels");
        };
        assert_eq!((width, height), (224, 112));
        assert!(pixels[0] > 200 && pixels[1] < 50 && pixels[2] < 50 && pixels[3] == 255);
    }
    #[test]
    fn decodes_camera_previews_and_rejects_invalid_data() {
        for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg] {
            let mut cursor = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(320, 240)
                .write_to(&mut cursor, format)
                .unwrap();
            assert!(thumbnail(cursor.into_inner()).is_ok());
        }
        assert!(thumbnail(vec![0; 16]).is_err());
    }
    #[test]
    fn history_only_changes_on_success_and_ignores_stale_results() {
        let mut b = Browser::new(Phone("usb-a".into()));
        let _ = b.load("/DCIM".into());
        let id = b.pending.unwrap();
        let _ = b.update(Event::Loaded(
            Uuid::new_v4(),
            "/wrong".into(),
            Ok((Access::System, vec![])),
        ));
        assert!(b.access.is_none() && b.pending == Some(id));
        let _ = b.update(Event::Loaded(
            id,
            "/DCIM".into(),
            Ok((Access::Media, vec![])),
        ));
        assert_eq!(b.back, ["/"]);
        let _ = b.update(Event::Back);
        let _ = b.update(Event::Loaded(
            b.pending.unwrap(),
            "/".into(),
            Err("USB".into()),
        ));
        assert_eq!(b.path, "/DCIM");
        assert_eq!(b.back, ["/"]);
        let _ = b.update(Event::Back);
        let _ = b.update(Event::Loaded(
            b.pending.unwrap(),
            "/".into(),
            Ok((Access::Media, vec![])),
        ));
        assert_eq!(b.forward, ["/DCIM"]);
        assert!(b.access == Some(Access::Media));
    }
}
