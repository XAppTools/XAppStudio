use super::*;
use iced::widget::column;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use xapp_signer::commands::{build::developer::Developer, connect::Connect};

#[derive(Default)]
pub(crate) struct Panel {
    operation: Option<&'static str>,
    fields: BTreeMap<&'static str, String>,
    busy: bool,
    result: String,
}
#[derive(Clone)]
pub(crate) enum Event {
    Choose(&'static str),
    Edit(&'static str, String),
    Run,
    Done(String),
}
#[derive(PartialEq, Eq)]
struct Form {
    name: &'static str,
    kind: &'static str,
    fields: &'static [&'static str],
    apple: bool,
}
impl std::fmt::Display for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.kind {
            "select-macos" => tr!("SDK · Seleziona macOS"),
            "reset-macos" => tr!("SDK · Rimuovi selezione macOS"),
            "verify-macos" => tr!("macOS · Verifica firma"),
            _ => self.name,
        })
    }
}
const FORMS: &[Form] = &[
    Form {
        name: "Apple ID · List developer teams",
        kind: "teams",
        fields: &[],
        apple: false,
    },
    Form {
        name: "SDK · Status",
        kind: "status",
        fields: &[],
        apple: false,
    },
    Form {
        name: "SDK · Select iPhoneOS",
        kind: "select",
        fields: &["path"],
        apple: false,
    },
    Form {
        name: "SDK · Select macOS",
        kind: "select-macos",
        fields: &["path", "arch"],
        apple: false,
    },
    Form {
        name: "SDK · Clear macOS selection",
        kind: "reset-macos",
        fields: &[],
        apple: false,
    },
    Form {
        name: "SDK · Install from XIP",
        kind: "install",
        fields: &["path"],
        apple: false,
    },
    Form {
        name: "SDK · Update iPhoneOS",
        kind: "update",
        fields: &[],
        apple: false,
    },
    Form {
        name: "SDK · Prepare iOS + macOS from XIP",
        kind: "prepare",
        fields: &["path"],
        apple: false,
    },
    Form {
        name: "SDK · Clear selection",
        kind: "reset",
        fields: &[],
        apple: false,
    },
    Form {
        name: "SDK · Delete installation",
        kind: "remove",
        fields: &["name", "confirm"],
        apple: false,
    },
    Form {
        name: "Tools · Install release tools",
        kind: "tools",
        fields: &[],
        apple: false,
    },
    Form {
        name: "Tools · Select Swift root",
        kind: "toolchain",
        fields: &["path"],
        apple: false,
    },
    Form {
        name: "Tools · Restore automatic selection",
        kind: "default-toolchain",
        fields: &[],
        apple: false,
    },
    Form {
        name: "Swift SDK · List",
        kind: "swift-list",
        fields: &[],
        apple: false,
    },
    Form {
        name: "Swift SDK · Install bundle",
        kind: "swift-install",
        fields: &["path"],
        apple: false,
    },
    Form {
        name: "Swift SDK · Delete bundle",
        kind: "swift-remove",
        fields: &["name", "confirm"],
        apple: false,
    },
    Form {
        name: "VS Code · Configure SourceKit-LSP",
        kind: "editor",
        fields: &["project", "sdk", "cli", "target", "scheme", "triple"],
        apple: false,
    },
    Form {
        name: "Xcode · Generate project",
        kind: "xcode",
        fields: &["project", "output"],
        apple: false,
    },
    Form {
        name: "iOS · Export .app",
        kind: "app",
        fields: &["project", "sdk", "target", "scheme", "triple", "output"],
        apple: false,
    },
    Form {
        name: "macOS · Build unsigned .app",
        kind: "macos",
        fields: &["source", "sdk", "bundle", "arch", "minimum", "output"],
        apple: false,
    },
    Form {
        name: "macOS · Verify signature",
        kind: "verify-macos",
        fields: &["app"],
        apple: false,
    },
    Form {
        name: "Apple · Verify team key",
        kind: "auth",
        fields: &[],
        apple: true,
    },
    Form {
        name: "Apple · List profiles",
        kind: "profiles",
        fields: &[],
        apple: true,
    },
    Form {
        name: "Apple · List certificates",
        kind: "certificates",
        fields: &[],
        apple: true,
    },
    Form {
        name: "Apple · List devices",
        kind: "devices",
        fields: &[],
        apple: true,
    },
    Form {
        name: "Apple · List bundle IDs",
        kind: "bundles",
        fields: &[],
        apple: true,
    },
    Form {
        name: "Apple · Download profile",
        kind: "download",
        fields: &["id", "output"],
        apple: true,
    },
    Form {
        name: "Apple · Create profile",
        kind: "create",
        fields: &["name", "profile_type", "bundle", "certificates", "devices"],
        apple: true,
    },
    Form {
        name: "Apple · Delete profile",
        kind: "delete",
        fields: &["id", "confirm"],
        apple: true,
    },
];
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_requests_match_domain_operations() {
        for form in FORMS {
            let mut panel = Panel::default();
            let _ = panel.update(Event::Choose(form.name));
            for &key in form.fields.iter().chain(&["key", "key_id", "issuer"]) {
                panel.fields.insert(key, "sample".into());
            }
            let request = panel.request(form);
            if form.kind == "teams" {
                assert_eq!(request, json!({"kind":"teams"}));
            } else if form.apple {
                serde_json::from_value::<Connect>(request).unwrap();
            } else {
                serde_json::from_value::<Developer>(request).unwrap();
            }
        }
    }
}
impl Panel {
    fn form(&self) -> Option<&'static Form> {
        FORMS.iter().find(|f| Some(f.name) == self.operation)
    }
    fn request(&self, form: &Form) -> Value {
        let mut action = json!({"kind":form.kind});
        for &key in form.fields {
            let v = self.fields.get(key).map(|s| s.trim()).unwrap_or_default();
            if v.is_empty()
                && (matches!(key, "target" | "scheme" | "triple")
                    || key == "sdk" && form.kind == "app")
            {
                continue;
            }
            action[key] = if matches!(key, "devices" | "certificates") {
                json!(
                    v.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                )
            } else {
                json!(v)
            };
        }
        if form.apple {
            json!({"key":self.fields.get("key"),"key_id":self.fields.get("key_id"),"issuer":self.fields.get("issuer"),"action":action})
        } else {
            action
        }
    }
    pub(crate) fn update(&mut self, event: Event) -> iced::Task<Msg> {
        match event {
            Event::Done(result) => {
                self.result = result;
                self.busy = false;
            }
            _ if self.busy => {}
            Event::Choose(name) => {
                self.operation = Some(name);
                self.fields
                    .retain(|key, _| matches!(*key, "key" | "issuer" | "key_id"));
                self.fields.insert("arch", "arm64".into());
                self.fields.insert("minimum", "13.0".into());
                if let Ok(path) = std::env::current_exe() {
                    let cli =
                        path.with_file_name(format!("xapp-signer{}", std::env::consts::EXE_SUFFIX));
                    if cli.is_file() {
                        self.fields.insert("cli", cli.display().to_string());
                    }
                }
                self.result.clear();
            }
            Event::Edit(key, value) => {
                self.fields.insert(key, value);
            }
            Event::Run => {
                if let Some(form) = self.form() {
                    let request = self.request(form);
                    self.busy = true;
                    self.result.clear();
                    return iced::Task::perform(
                        async move {
                            let work = async {
                                let value = if form.kind == "teams" {
                                    serde_json::to_value(
                                        xapp_signer::commands::account::list_teams(None).await?,
                                    )?
                                } else if form.apple {
                                    serde_json::from_value::<Connect>(request)?.run().await?
                                } else {
                                    let job = serde_json::from_value::<Developer>(request)?;
                                    tokio::task::spawn_blocking(move || job.run()).await??
                                };
                                Ok::<_, anyhow::Error>(serde_json::to_string_pretty(&value)?)
                            };
                            work.await.unwrap_or_else(|e| format!("{e:#}"))
                        },
                        |s| Msg::Developer(Event::Done(s)),
                    );
                }
            }
        }
        iced::Task::none()
    }
    pub(super) fn view(&self) -> El<'_> {
        let mut body = column![text("Developer tools").font(bold())].spacing(10);
        if self.busy {
            return tile(body.push(hint("Working…")));
        }
        let names = FORMS.iter().collect::<Vec<_>>();
        body = body.push(
            pick_list(names, self.form(), |v| {
                Msg::Developer(Event::Choose(v.name))
            })
            .placeholder("Choose operation")
            .width(Fill)
            .padding(10),
        );
        if let Some(form) = self.form() {
            let auth: &[&str] = if form.apple {
                &["key", "key_id", "issuer"]
            } else {
                &[]
            };
            for &key in auth.iter().chain(form.fields) {
                let label = match key {
                    "key" => "Team key · path to .p8 file",
                    "issuer" => "Issuer ID",
                    "key_id" => "Key ID",
                    "certificates" => "Certificate IDs · comma separated",
                    "devices" => "Device resource IDs · comma separated, optional",
                    "confirm" => "Repeat the exact name or ID to confirm deletion",
                    "sdk" if form.kind == "app" => "SDK · optional if selected",
                    "target" => "Target · optional",
                    "scheme" => "Xcode scheme · optional",
                    "triple" => "Target triple · optional",
                    "cli" => "Path to xapp-signer CLI",
                    "profile_type" => "Profile type · e.g. IOS_APP_DEVELOPMENT",
                    "bundle" if form.apple => "Bundle ID resource ID",
                    "output" => "New output path",
                    "source" => "Source file or directory",
                    "arch" if form.kind == "select-macos" => {
                        tr!("Architettura · arm64, x86_64 o universal")
                    }
                    "arch" => "Architecture · arm64 or x86_64",
                    _ => key,
                };
                body = body.push(hint(label)).push(
                    text_input(
                        label,
                        self.fields.get(key).map(String::as_str).unwrap_or_default(),
                    )
                    .on_input(move |s| Msg::Developer(Event::Edit(key, s)))
                    .padding(8),
                );
            }
            if matches!(
                form.kind,
                "app" | "xcode" | "editor" | "macos" | "toolchain"
            ) {
                body = body.push(hint(
                    "Use trusted inputs. Build tools and package manifests can execute code.",
                ));
            }
            body = body.push(action(
                if form.fields.contains(&"confirm") {
                    "Delete permanently"
                } else {
                    "Run"
                },
                Some(Msg::Developer(Event::Run)),
                true,
            ));
        }
        if !self.result.is_empty() {
            body = body.push(text(&self.result).size(14));
        }
        tile(body)
    }
}
