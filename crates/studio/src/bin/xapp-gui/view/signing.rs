use super::*;
use iced::widget::column;

impl App {
    pub(super) fn signing_dialog(draft: &Signing) -> El<'_> {
        let method = draft.method;
        let choice = |m: Method| {
            let weight = if matches!(m, Method::Apple | Method::Original) {
                3
            } else {
                2
            };
            action(m.label(), Some(Msg::Method(m)), method == m)
                .width(iced::Length::FillPortion(weight))
                .padding([9, 5])
        };
        let methods = row![
            choice(Method::Apple),
            choice(Method::Pem),
            choice(Method::P12),
            choice(Method::Adhoc),
            choice(Method::Original)
        ]
        .spacing(6);
        let mut form = column![hint(method.description())].spacing(12);
        if method == Method::Apple {
            form = form.push(hint(tr!("Accedi dalla schermata principale. Anisette usa il PC per impostazione predefinita. Puoi scegliere il Mac remoto quando accedi.")));
        }
        if method.local() {
            let field = |label: &'static str, input, path: &Option<std::path::PathBuf>| {
                row![
                    action(label, Some(Msg::Pick(input)), false).width(146),
                    text(
                        path.as_ref()
                            .map_or_else(|| tr!("Nessun file").into(), |p| p.display().to_string())
                    )
                    .size(14)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .width(Fill)
                ]
                .align_y(Center)
                .spacing(10)
            };
            if method == Method::Pem {
                form = form
                    .push(field(tr!("Certificato…"), Input::Cert, &draft.cert))
                    .push(field(tr!("Chiave privata…"), Input::Key, &draft.key));
            } else {
                form = form.push(field(tr!("Archivio P12…"), Input::Archive, &draft.cert));
            }
            form = form.push(
                row![
                    action(tr!("Profili…"), Some(Msg::Pick(Input::Profiles)), false).width(146),
                    hint(tr!(
                        "Seleziona insieme un profilo per l’app e uno per ogni estensione."
                    ))
                    .width(Fill)
                ]
                .align_y(Center)
                .spacing(10),
            );
            for path in &draft.profiles {
                form = form.push(
                    text(path.to_string_lossy())
                        .size(14)
                        .wrapping(text::Wrapping::WordOrGlyph),
                );
            }
        }
        let details = if method.local() {
            scrollable(form.padding(iced::Padding::ZERO.right(14))).height(Fill)
        } else {
            scrollable(form)
        };
        tile(
            column![
                heading(tr!("Metodo di firma")),
                methods,
                details,
                rule::horizontal(1).style(divider),
                row![
                    space::horizontal(),
                    back(),
                    action(tr!("Applica"), draft.complete().then_some(Msg::Apply), true)
                ]
                .spacing(10)
            ]
            .spacing(12),
        )
    }

    pub(super) fn options<'a>(&'a self, draft: &'a Advanced) -> El<'a> {
        let mut form = column![
            row![
                heading(tr!("Opzioni avanzate")),
                space::horizontal(),
                action(tr!("Ripristina"), Some(Msg::Edit(Edit::Reset)), false)
            ]
            .align_y(Center),
            hint(tr!(
                "Lascia vuoti i campi per mantenere i valori originali."
            )),
            row![
                labeled_input(
                    tr!("Nome app"),
                    text_input(tr!("Nome originale"), &draft.name)
                        .on_input(|s| Msg::Edit(Edit::Name(s)))
                ),
                labeled_input(
                    tr!("Versione e build"),
                    text_input(tr!("Es. 1.2.3"), &draft.version)
                        .on_input(|s| Msg::Edit(Edit::Version(s)))
                )
            ]
            .spacing(12),
            checkbox(draft.sharing)
                .label(tr!("Abilita condivisione file (cartella Documenti)"))
                .on_toggle(|v| Msg::Edit(Edit::Sharing(v))),
            row![
                action(tr!("Scegli icona…"), Some(Msg::Edit(Edit::PickIcon)), false),
                text(
                    draft
                        .icon
                        .as_ref()
                        .map_or_else(|| tr!("PNG o JPEG").into(), |p| p.display().to_string())
                )
                .width(Fill)
                .size(14)
                .color(DIM),
                action(
                    tr!("Rimuovi"),
                    draft.icon.as_ref().map(|_| Msg::Edit(Edit::Icon(None))),
                    false
                )
            ]
            .spacing(10)
            .align_y(Center),
            rule::horizontal(1).style(divider),
            text(tr!("Tweak e librerie dinamiche"))
                .font(bold())
                .size(17)
        ]
        .spacing(14);
        if self.file.as_ref().is_some_and(|p| p.rights.enabled()) {
            form = form.push(hint(tr!("Tweak non disponibili. Questa IPA richiede la conservazione dei permessi originali.")));
        } else {
            form = form.push(hint(tr!("Usa solo librerie attendibili. Il codice verrà eseguito con i permessi dell’app.")))
                .push(row![
                    action(tr!("+ File .dylib"), Some(Msg::Edit(Edit::PickDylibs)), false),
                    action(tr!("+ Cartelle .framework"), Some(Msg::Edit(Edit::PickFrameworks)), false)
                ].spacing(10));
            for (index, path) in draft.tweaks.iter().enumerate() {
                form = form.push(
                    row![
                        text(path.display().to_string()).size(14).width(Fill),
                        action(tr!("Rimuovi"), Some(Msg::Edit(Edit::Remove(index))), false)
                    ]
                    .spacing(10)
                    .align_y(Center),
                );
            }
        }
        tile(
            form.push(
                row![
                    space::horizontal(),
                    back(),
                    action(tr!("Applica"), Some(Msg::Apply), true)
                ]
                .spacing(10),
            ),
        )
    }

    pub(super) fn confirmation<'a>(&'a self, out: &'a Option<std::path::PathBuf>) -> El<'a> {
        let install = out.is_none();
        let method = self.signing.method;
        let original = method == Method::Original;
        let mut form = column![
            tag(tr!("CONTROLLO FINALE")).color(CYAN),
            heading(match (install, original) {
                (true, true) => tr!("Installa senza modifiche"),
                (false, true) => tr!("Copia IPA"),
                (true, false) if self.wifi => "Firma e installa via Wi-Fi",
                (true, false) => tr!("Firma e installa via USB"),
                _ => tr!("Firma ed esporta"),
            }),
        ]
        .spacing(12);
        if let Some(file) = &self.file {
            form = form.push(package_identity(file));
        }
        form = form
            .push(rule::horizontal(1).style(divider))
            .push(review_item(tr!("Metodo"), method.label()));
        if let Some(path) = out {
            form = form.push(review_item(tr!("Destinazione"), path.to_string_lossy()));
        } else if let Some(phone) = &self.selected {
            form = form.push(review_item(
                tr!("Dispositivo"),
                format!("{} · {phone}", if self.wifi { "Wi-Fi" } else { "USB" }),
            ));
        }
        if let Some(target) = &self.renewal {
            form = form.push(
                text(tr!("Reinstalla {}  ·  Team {}", target.app, target.team))
                    .color(WARN)
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
        }
        if method.local() {
            if let Some(cert) = &self.signing.cert {
                let label = if method == Method::P12 {
                    tr!("Archivio P12")
                } else {
                    tr!("Certificato")
                };
                form = form.push(review_item(label, cert.to_string_lossy()));
            }
            if let Some(key) = &self.signing.key {
                form = form.push(review_item(tr!("Chiave privata"), key.to_string_lossy()));
            }
            for path in &self.signing.profiles {
                form = form.push(review_item(tr!("Profilo"), path.to_string_lossy()));
            }
            if method == Method::P12 {
                form = form.push(labeled_input(
                    tr!("Password P12"),
                    text_input(tr!("Lascia vuoto se assente"), &self.password)
                        .secure(true)
                        .on_input(Msg::Password),
                ));
            }
            if install {
                form = form.push(hint(tr!(
                    "I profili devono autorizzare il dispositivo. Nessuna registrazione automatica."
                )));
            }
        } else {
            if method == Method::Apple {
                form = form.push(review_item(
                    tr!("Account"),
                    self.account.as_deref().unwrap_or_default(),
                ));
                if install {
                    form = form.push(hint(tr!("Il dispositivo verrà registrato se necessario. Un identificatore diverso può creare una seconda copia dell’app.")));
                }
            }
            form = form.push(hint(method.description()));
        }
        if !original {
            for change in self.advanced.changes() {
                form = form.push(text(change).size(15).color(CYAN));
            }
        }
        if self.allow && method.provisioned() {
            form =
                form.push(text(tr!("Hai consentito la firma anche senza multicast.")).color(WARN));
        }
        tile(
            form.push(rule::horizontal(1).style(divider)).push(
                row![
                    space::horizontal(),
                    back(),
                    action(
                        if install {
                            tr!("Conferma e installa")
                        } else if original {
                            tr!("Copia IPA")
                        } else {
                            tr!("Conferma e firma")
                        },
                        Some(Msg::Start),
                        true
                    )
                ]
                .spacing(10),
            ),
        )
    }
}
