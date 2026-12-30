use super::{
    Msg, Phone,
    monitor::{Action, Event as DebugEvent, Monitor, log_stream},
};
use anyhow::Context;
use futures::StreamExt;
use iced::{
    Task,
    task::Handle,
    widget::{Id, operation},
};
use std::{collections::BTreeSet, io::Write, path::Path, time::Duration};
use xapp_signer::commands::device::debug::{self, Diagnostics, Logs};

pub fn log_parts(line: &str) -> Option<(&str, &str, &str, &str)> {
    let (prefix, body) = line.split_once("] ")?;
    let header = &line[..prefix.len() + 1];
    let (stamp, source) = match header.split_at_checked(16) {
        Some((stamp, rest))
            if stamp.as_bytes()[9] == b':'
                && stamp.as_bytes()[12] == b':'
                && stamp.ends_with(' ') =>
        {
            (stamp.trim_end(), rest)
        }
        _ => ("", header),
    };
    let (level, message) = body
        .strip_prefix('<')
        .and_then(|s| s.split_once(">:"))
        .filter(|(level, _)| !level.is_empty() && level.bytes().all(|b| b.is_ascii_alphabetic()))
        .map_or(("", body), |(level, msg)| {
            (level, msg.strip_prefix(' ').unwrap_or(msg))
        });
    Some((stamp, source, level, message))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Debug,
    Info,
    Warning,
    Error,
}

impl Level {
    pub fn parse(label: &str) -> Option<Self> {
        match label.to_ascii_lowercase().as_str() {
            "debug" => Some(Self::Debug),
            "info" | "notice" => Some(Self::Info),
            "warning" | "warn" => Some(Self::Warning),
            "error" | "err" | "fault" | "critical" | "alert" | "emergency" => Some(Self::Error),
            _ => None,
        }
    }
}

struct LogRecord {
    level: Option<Level>,
    text: String,
}

impl LogRecord {
    fn matches(&self, levels: &BTreeSet<Level>, term: &str) -> bool {
        (levels.is_empty() || self.level.is_some_and(|level| levels.contains(&level)))
            && (term.is_empty() || self.text.to_lowercase().contains(term))
    }
}

fn save_log(path: &Path, content: &str) -> anyhow::Result<()> {
    let dir = path
        .parent()
        .context(xapp_signer::tr!("Scegli una cartella per il file di log."))?;
    let mut file = tempfile::NamedTempFile::new_in(dir).context(xapp_signer::tr!(
        "Scegli una cartella con accesso in scrittura."
    ))?;
    file.write_all(content.as_bytes())?;
    file.flush()?;
    file.persist_noclobber(path).context(xapp_signer::tr!(
        "Salvataggio non riuscito. Scegli un nome file nuovo."
    ))?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Syslog,
    Processes,
    Debug,
}

#[derive(Clone)]
pub enum Event {
    Debug(DebugEvent),
    Refresh,
    Expand,
    CopyValue(String),
    Details(Result<debug::details::Details, String>),
    Snapshot(Result<Diagnostics, String>),
    Tab(Tab),
    Scrolled { from_top: f32, from_bottom: f32 },
    Search(String),
    Filter(Option<Level>),
    Export,
    Saved(Option<Result<String, String>>),
    Toggle,
    Clear,
    Records(u64, Vec<Result<String, String>>),
}

pub struct Console {
    pub debug: Monitor,
    pub debug_error: Option<String>,
    pub info: Option<Diagnostics>,
    pub loading: bool,
    pub expanded: bool,
    pub reading_details: bool,
    pub details: Option<Result<debug::details::Details, String>>,
    pub failure: Option<String>,
    pub log_error: Option<String>,
    pub tab: Tab,
    pub log_id: Id,
    pub follow_tail: bool,
    search: [String; 2],
    lines: Vec<LogRecord>,
    levels: BTreeSet<Level>,
    log_term: String,
    // No index is needed when every record is visible.
    matching: Option<Vec<usize>>,
    pub exporting: bool,
    pub saved: Option<Result<String, String>>,
    generation: u64,
    stream: Option<Handle>,
}

impl Console {
    pub fn new(phone: Phone, preferred: Option<String>) -> Self {
        Self {
            debug: Monitor::new(super::Tool::Debug, phone, preferred),
            debug_error: None,
            info: None,
            loading: false,
            expanded: false,
            reading_details: false,
            details: None,
            failure: None,
            log_error: None,
            tab: Tab::Syslog,
            log_id: Id::unique(),
            follow_tail: true,
            search: Default::default(),
            lines: Vec::new(),
            levels: BTreeSet::new(),
            log_term: String::new(),
            matching: None,
            exporting: false,
            saved: None,
            generation: 0,
            stream: None,
        }
    }

    pub fn streaming(&self) -> bool {
        self.stream.is_some()
    }
    pub fn query(&self) -> &str {
        &self.search[(self.tab == Tab::Processes) as usize]
    }

    pub fn log_count(&self) -> usize {
        self.lines.len()
    }

    pub fn level_selected(&self, level: Option<Level>) -> bool {
        level.map_or_else(|| self.levels.is_empty(), |l| self.levels.contains(&l))
    }

    pub fn visible_logs(&self) -> impl ExactSizeIterator<Item = (Option<Level>, &str)> {
        let count = self.matching.as_ref().map_or(self.lines.len(), Vec::len);
        (0..count).map(move |i| {
            let record = &self.lines[self.matching.as_ref().map_or(i, |indices| indices[i])];
            (record.level, record.text.as_str())
        })
    }

    fn refilter_logs(&mut self) {
        if self.levels.is_empty() && self.log_term.is_empty() {
            self.matching = None;
            return;
        }
        let matching = self.matching.get_or_insert_with(Vec::new);
        matching.clear();
        matching.extend(
            self.lines.iter().enumerate().filter_map(|(i, record)| {
                record.matches(&self.levels, &self.log_term).then_some(i)
            }),
        );
    }

    fn append_log(&mut self, text: String) {
        let level = log_parts(&text).and_then(|(_, _, label, _)| Level::parse(label));
        let record = LogRecord { level, text };
        if let Some(matching) = &mut self.matching
            && record.matches(&self.levels, &self.log_term)
        {
            matching.push(self.lines.len());
        }
        self.lines.push(record);
    }

    pub fn visible_processes(&self) -> String {
        let Some(Ok(list)) = self.info.as_ref().map(|d| &d.processes) else {
            return String::new();
        };
        let term = self.search[1].trim().to_lowercase();
        list.iter()
            .map(|(pid, name)| format!("{pid:>7}    {name}"))
            .filter(|s| term.is_empty() || s.to_lowercase().contains(&term))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn snapshot(&self) -> String {
        let mut text = String::new();
        for (_, line) in self.visible_logs() {
            text.push_str(line);
            text.push('\n');
        }
        text
    }

    fn load_details(&mut self) -> Task<Event> {
        let Some(info) = &self.info else {
            return Task::none();
        };
        if !self.expanded || self.loading || self.reading_details || self.details.is_some() {
            return Task::none();
        }
        let id = self.debug.phone.0.clone();
        let version = info.version.clone();
        self.reading_details = true;
        Task::perform(
            async move {
                // Keep the non-Send Instruments session on one worker thread.
                tokio::task::spawn_blocking(move || {
                    tokio::runtime::Handle::current().block_on(async move {
                        tokio::time::timeout(
                            Duration::from_secs(12),
                            debug::details::read(id, version),
                        )
                        .await
                        .context(xapp_signer::tr!(
                            "Timeout dettagli USB. Sblocca il dispositivo e aggiorna."
                        ))?
                    })
                })
                .await
                .context(xapp_signer::tr!("Lettura dei dettagli interrotta."))
                .and_then(|r| r)
                .map_err(|e| format!("{e:#}"))
            },
            Event::Details,
        )
    }

    pub fn update(&mut self, event: Event) -> Task<Event> {
        match event {
            Event::Expand => {
                self.expanded = !self.expanded;
                return self.load_details();
            }
            Event::CopyValue(value) => return iced::clipboard::write(value),
            Event::Details(result) => {
                self.reading_details = false;
                self.details = Some(result);
            }
            Event::Refresh if !self.loading && !self.reading_details => {
                self.details = None;
                self.loading = true;
                self.failure = None;
                let id = self.debug.phone.0.clone();
                return Task::perform(
                    async move {
                        tokio::time::timeout(Duration::from_secs(16), debug::diagnostics(id))
                            .await
                            .context(xapp_signer::tr!(
                                "Timeout USB. Sblocca il dispositivo e riprova."
                            ))
                            .and_then(|r| r)
                            .map_err(|e| format!("{e:#}"))
                    },
                    Event::Snapshot,
                );
            }
            Event::Snapshot(result) => {
                self.loading = false;
                self.failure = result.as_ref().err().cloned();
                self.info = result.ok();
                return self.load_details();
            }
            Event::Tab(tab) => {
                if self.tab != tab {
                    self.tab = tab;
                    self.follow_tail = true;
                    if tab == Tab::Debug && self.debug.version.is_none() && self.debug.idle() {
                        return self.update(Event::Debug(DebugEvent::Command(Action::Inspect)));
                    }
                }
            }
            Event::Debug(event) => {
                return self
                    .debug
                    .update(event, &mut self.debug_error)
                    .map(|msg| match msg {
                        Msg::Debug(event) => Event::Debug(event),
                        Msg::Failure(reason) => Event::Debug(DebugEvent::Result(Err(reason))),
                        _ => unreachable!("Unexpected device worker message"),
                    });
            }
            Event::Scrolled {
                from_top,
                from_bottom,
            } if self.tab == Tab::Syslog && !self.lines.is_empty() => {
                let at_bottom = from_bottom <= f32::EPSILON;
                if self.follow_tail != at_bottom {
                    self.follow_tail = at_bottom;
                    // Iced measures the offset from the active anchor. Convert only on a switch.
                    return operation::scroll_to(
                        self.log_id.clone(),
                        operation::AbsoluteOffset {
                            x: 0.0,
                            y: if at_bottom { 0.0 } else { from_top },
                        },
                    );
                }
            }
            Event::Search(s) if self.tab == Tab::Processes => self.search[1] = s,
            Event::Search(s) => {
                let term = s.trim().to_lowercase();
                self.search[0] = s;
                if self.log_term != term {
                    self.log_term = term;
                    self.refilter_logs();
                }
            }
            Event::Filter(level) => {
                if let Some(level) = level {
                    if !self.levels.insert(level) {
                        self.levels.remove(&level);
                    }
                } else if self.levels.is_empty() {
                    return Task::none();
                } else {
                    self.levels.clear();
                }
                self.refilter_logs();
            }
            Event::Clear => {
                self.lines = Vec::new();
                if let Some(matching) = &mut self.matching {
                    *matching = Vec::new();
                }
                self.follow_tail = true;
                self.saved = None;
            }
            Event::Export if self.tab == Tab::Syslog && !self.exporting => {
                let content = self.snapshot();
                if content.is_empty() {
                    return Task::none();
                }
                self.exporting = true;
                self.saved = None;
                return Task::perform(
                    async move {
                        let file = rfd::AsyncFileDialog::new()
                            .set_title(xapp_signer::tr!("Esporta i messaggi visibili"))
                            .add_filter(xapp_signer::tr!("Log di testo"), &["log", "txt"])
                            .set_file_name("ios-syslog.log")
                            .save_file()
                            .await?;
                        let path = file.path().to_owned();
                        let result = tokio::task::spawn_blocking(move || {
                            save_log(&path, &content)?;
                            Ok::<_, anyhow::Error>(xapp_signer::tr!(
                                "Salvato in {}",
                                path.display()
                            ))
                        })
                        .await
                        .context(xapp_signer::tr!("Esportazione interrotta."))
                        .and_then(|r| r);
                        Some(result.map_err(|e| format!("{e:#}")))
                    },
                    Event::Saved,
                );
            }
            Event::Saved(result) => {
                self.exporting = false;
                self.saved = result;
            }

            Event::Toggle if self.streaming() => self.stream = None,
            Event::Toggle => {
                self.log_error = None;
                self.generation += 1;
                let generation = self.generation;
                let stream = log_stream(Logs::system(self.debug.phone.0.clone()))
                    .ready_chunks(128)
                    .then(|batch| async move {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        batch
                    });
                let (task, handle) =
                    Task::run(stream, move |batch| Event::Records(generation, batch)).abortable();
                self.stream = Some(handle.abort_on_drop());
                return task;
            }
            Event::Records(generation, batch)
                if self.streaming() && self.generation == generation =>
            {
                for record in batch {
                    match record {
                        Ok(line) => self.append_log(line),
                        Err(e) => {
                            self.log_error = Some(e);
                            self.stream = None;
                            break;
                        }
                    }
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
    fn levels_combine_with_text_and_only_match_the_header() {
        let mut c = Console::new(Phone("usb".into()), None);
        let _ = c.update(Event::Toggle);
        let _ = c.update(Event::Records(
            1,
            [
                "Demo[17] <Debug>: trace",
                "Demo[17] <Notice>: loaded",
                "Other[13] <Info>: ready",
                "Demo[17] <Warning>: check",
                "Demo[17] <Fault>: failed",
                "Other[13] <Error>: missing",
                "raw <Error>: unclassified",
            ]
            .map(|s| Ok(s.into()))
            .into(),
        ));
        assert_eq!(c.visible_logs().count(), 7);
        let _ = c.update(Event::Filter(Some(Level::Info)));
        assert_eq!(c.visible_logs().count(), 2);
        let _ = c.update(Event::Filter(Some(Level::Info)));
        assert!(c.level_selected(None));
        let _ = c.update(Event::Filter(Some(Level::Warning)));
        let _ = c.update(Event::Filter(Some(Level::Error)));
        let _ = c.update(Event::Search("demo".into()));
        assert_eq!(
            c.snapshot(),
            "Demo[17] <Warning>: check\nDemo[17] <Fault>: failed\n"
        );
        let _ = c.update(Event::Filter(None));
        assert_eq!(c.visible_logs().count(), 4);
        let _ = c.update(Event::Filter(Some(Level::Debug)));
        assert_eq!(c.snapshot(), "Demo[17] <Debug>: trace\n");
        let _ = c.update(Event::Search("absent".into()));
        let _ = c.update(Event::Export);
        assert!(!c.exporting);
    }

    #[test]
    fn export_freezes_visible_utf8_records_and_preserves_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ios.log");
        let mut c = Console::new(Phone("usb".into()), None);
        let _ = c.update(Event::Toggle);
        let _ = c.update(Event::Records(
            1,
            vec![
                Ok("Demo[9] <Error>: città\nseconda riga".into()),
                Ok("Demo[9] <Info>: ignored".into()),
            ],
        ));
        let _ = c.update(Event::Filter(Some(Level::Error)));
        let snapshot = c.snapshot();
        let _ = c.update(Event::Clear);
        save_log(&path, &snapshot).unwrap();
        assert!(save_log(&path, "different").is_err());
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "Demo[9] <Error>: città\nseconda riga\n"
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn syslog_only_follows_new_records_at_the_bottom() {
        let mut c = Console::new(Phone("usb".into()), None);
        let _ = c.update(Event::Toggle);
        let batch = || Event::Records(1, vec![Ok("Demo[1]".into())]);
        let _ = c.update(batch());
        assert!(c.follow_tail);
        let _ = c.update(Event::Scrolled {
            from_top: 120.0,
            from_bottom: 1.0,
        });
        assert!(!c.follow_tail);
        let _ = c.update(batch());
        let _ = c.update(Event::Scrolled {
            from_top: 120.0,
            from_bottom: 25.0,
        });
        assert!(!c.follow_tail);
        assert_eq!(c.log_count(), 2);
        let _ = c.update(Event::Scrolled {
            from_top: 145.0,
            from_bottom: 0.0,
        });
        let _ = c.update(batch());
        assert!(c.follow_tail);
        let _ = c.update(Event::Scrolled {
            from_top: 0.0,
            from_bottom: 170.0,
        });
        assert!(!c.follow_tail);
        let _ = c.update(Event::Clear);
        assert!(c.follow_tail);
    }

    #[test]
    fn syslog_retains_history_until_clear_and_rejects_late_batches() {
        let mut c = Console::new(Phone("usb".into()), None);
        let _ = c.update(Event::Toggle);
        let _ = c.update(Event::Records(
            1,
            (0..502).map(|i| Ok(format!("Demo[{i}]"))).collect(),
        ));
        let snapshot = c.snapshot();
        assert_eq!(snapshot.lines().count(), 502);
        assert!(snapshot.starts_with("Demo[0]\n"));
        assert!(snapshot.ends_with("Demo[501]\n"));
        let _ = c.update(Event::Search("demo[31]".into()));
        assert_eq!(c.snapshot(), "Demo[31]\n");
        let _ = c.update(Event::Clear);
        assert!(c.streaming());
        assert_eq!(c.log_count(), 0);
        assert_eq!(c.visible_logs().len(), 0);
        let _ = c.update(Event::Records(
            1,
            vec![Ok("Demo[31] new".into()), Ok("Other".into())],
        ));
        assert_eq!(c.snapshot(), "Demo[31] new\n");
        let _ = c.update(Event::Toggle);
        let _ = c.update(Event::Clear);
        let _ = c.update(Event::Toggle);
        let _ = c.update(Event::Records(1, vec![Ok("old".into())]));
        assert_eq!(c.log_count(), 0);
        let _ = c.update(Event::Records(2, vec![Err("USB".into())]));
        assert!(!c.streaming());
        assert_eq!(c.log_error.as_deref(), Some("USB"));
    }

    #[test]
    fn syslog_keeps_filtered_batches_in_order_during_a_process_refresh() {
        let mut c = Console::new(Phone("usb".into()), None);
        let _ = c.update(Event::Toggle);
        let _ = c.update(Event::Records(
            1,
            vec![Ok("Demo[1] <Error>: città".into()), Ok("raw".into())],
        ));
        let _ = c.update(Event::Search(" CITTÀ ".into()));
        let _ = c.update(Event::Filter(Some(Level::Error)));
        assert!(c.level_selected(Some(Level::Error)));
        assert_eq!(c.visible_logs().len(), 1);
        let _ = c.update(Event::Tab(Tab::Processes));
        let _ = c.update(Event::Search("other".into()));
        assert_eq!(c.update(Event::Refresh).units(), 1);
        assert_eq!(c.update(Event::Refresh).units(), 0);
        let _ = c.update(Event::Records(
            1,
            vec![
                Ok("Demo[2] <Info>: città".into()),
                Ok("Demo[3] <Err>: altro".into()),
                Ok("Demo[4] <Fault>: Città".into()),
            ],
        ));
        let _ = c.update(Event::Snapshot(Ok(Diagnostics {
            model: "model".into(),
            version: "17".into(),
            developer: Ok(true),
            processes: Ok(vec![(2, "Other".into()), (3, "Demo".into())]),
        })));
        assert_eq!(c.visible_processes().trim(), "2    Other");
        let _ = c.update(Event::Tab(Tab::Syslog));
        assert!(c.streaming() && !c.loading);
        assert_eq!(c.query(), " CITTÀ ");
        assert_eq!(c.log_count(), 5);
        assert_eq!(c.visible_logs().len(), 2);
        assert_eq!(
            c.snapshot(),
            "Demo[1] <Error>: città\nDemo[4] <Fault>: Città\n"
        );
        let _ = c.update(Event::Filter(None));
        assert_eq!(c.visible_logs().len(), 3);
        let _ = c.update(Event::Search(String::new()));
        assert_eq!(c.visible_logs().len(), 5);
        assert_eq!(c.visible_logs().nth(1), Some((None, "raw")));
    }

    #[test]
    fn copying_a_diagnostic_schedules_one_action_and_preserves_the_device() {
        let mut c = Console::new(Phone("usb".into()), None);
        for value in ["usb", "12.34 GB", "In carica"] {
            let task = c.update(Event::CopyValue(value.into()));
            assert_eq!(task.units(), 1);
            assert_eq!(c.debug.phone.0, "usb");
        }
    }

    #[test]
    fn advanced_details_are_lazy_and_refresh_with_the_snapshot() {
        let mut c = Console::new(Phone("usb".into()), None);
        let snapshot = || {
            Event::Snapshot(Ok(Diagnostics {
                model: "model".into(),
                version: "17".into(),
                developer: Ok(true),
                processes: Ok(vec![]),
            }))
        };
        let _ = c.update(snapshot());
        assert!(!c.expanded && !c.reading_details);
        let _ = c.update(Event::Expand);
        assert!(c.expanded && c.reading_details);
        assert_eq!(c.update(Event::Refresh).units(), 0);
        assert!(!c.loading && c.reading_details);
        let _ = c.update(Event::Details(Ok(Default::default())));
        let _ = c.update(Event::Expand);
        assert!(!c.expanded);
        let _ = c.update(Event::Expand);
        assert!(c.expanded && !c.reading_details && c.details.is_some());
        let _ = c.update(Event::Refresh);
        assert!(c.loading && c.details.is_none());
        let _ = c.update(snapshot());
        assert!(c.reading_details);
        let _ = c.update(Event::Details(Err("USB".into())));
        assert!(!c.reading_details && c.info.is_some());
    }

    #[test]
    fn process_filter_is_independent_and_failed_refresh_invalidates_snapshot() {
        let mut c = Console::new(Phone("usb".into()), None);
        let _ = c.update(Event::Snapshot(Ok(Diagnostics {
            model: "model".into(),
            version: "17".into(),
            developer: Ok(true),
            processes: Ok(vec![(42, "Demo".into()), (66, "Other".into())]),
        })));
        let _ = c.update(Event::Toggle);
        let _ = c.update(Event::Tab(Tab::Processes));
        let _ = c.update(Event::Records(1, vec![Ok("Demo[42] ready".into())]));
        let _ = c.update(Event::Search("42".into()));
        assert_eq!(c.visible_processes().trim(), "42    Demo");
        let _ = c.update(Event::Tab(Tab::Syslog));
        assert!(c.streaming());
        assert_eq!(c.snapshot(), "Demo[42] ready\n");
        assert!(c.query().is_empty());
        let _ = c.update(Event::Snapshot(Err("offline".into())));
        assert!(c.info.is_none());
    }
}
