use super::*;
use iced::widget::column;

impl App {
    pub(super) fn certificates_view<'a>(
        &'a self,
        data: &'a crate::account::certificates::Inventory,
        pending: &'a Option<crate::account::certificates::Active>,
    ) -> El<'a> {
        let mut body = column![
            text(&data.email).font(bold()),
            tag(tr!("Team Apple  ·  {}", data.team)),
        ]
        .spacing(12);
        let details = |c: &xapp_signer::commands::account::certificates::Active| {
            column![
                text(c.name.clone()).font(bold()),
                text(tr!(
                    "Macchina  ·  {}",
                    c.machine.as_deref().unwrap_or(tr!("Non indicata"))
                )),
                text(tr!("Seriale  ·  {}", c.serial)),
                text(tr!(
                    "Scadenza UTC  ·  {}",
                    c.expires
                        .to_xml_format()
                        .trim_end_matches('Z')
                        .replace('T', " ")
                ))
                .color(DIM)
            ]
            .spacing(6)
        };
        if let Some(target) = pending {
            body = body.push(tile(column![
                heading(tr!("Revocare questo certificato?")),
                details(target),
                text(tr!("La revoca è irreversibile e riguarda tutto il team. Le app firmate con questo certificato potrebbero non avviarsi più. Dovrai firmarle e installarle di nuovo.")).color(WARN),
                row![action(tr!("Annulla"), Some(Msg::Cancel), false),
                    action(tr!("Conferma revoca"), Some(Msg::ConfirmRevocation), true).style(destructive)].spacing(10)
            ].spacing(16)));
        } else {
            if let Some(serial) = &data.revoked {
                body = body.push(
                    text(tr!("Apple ha accettato la revoca del seriale {serial}.",)).color(GREEN),
                );
            }
            body = body.push(
                row![
                    text(tr!("Certificati attivi ({})", data.entries.len()))
                        .font(bold())
                        .width(Fill),
                    action(tr!("Aggiorna"), Some(Msg::Certificates), false)
                ]
                .align_y(Center),
            );
            if data.entries.is_empty() {
                body = body.push(
                    text(tr!(
                        "Nessun certificato di sviluppo attivo per questo team."
                    ))
                    .color(DIM),
                );
            }
            for entry in &data.entries {
                body = body.push(tile(
                    row![
                        details(entry).width(Fill),
                        action(tr!("Revoca…"), Some(Msg::Revoke(entry.clone())), false)
                    ]
                    .align_y(Center)
                    .spacing(12),
                ));
            }
        }
        body.into()
    }
    pub(super) fn login_view(&self, remote_mac: bool) -> El<'_> {
        let submit = self.valid_login().then_some(Msg::Submit);
        let form = column![
            heading(tr!("Accedi con Apple ID")),
            labeled_input("Apple ID", text_input(tr!("Email o numero di telefono"), &self.email)
                .on_input(Msg::Email)
                .on_submit(Msg::Tab(false))),
            labeled_input(tr!("Password"), text_input(tr!("Password Apple"), &self.password)
                .on_input(Msg::Password)
                .secure(true)
                .on_submit_maybe(submit.clone())),
            hint(if cfg!(windows) {
                tr!("Solo Apple riceve le credenziali e i codici di verifica. XAppStudio protegge la sessione con DPAPI e non salva la password.")
            } else {
                tr!("Solo Apple riceve le credenziali e i codici di verifica. XAppStudio non salva la password.")
            }),
            rule::horizontal(1).style(divider)
        ].spacing(12);
        let form = form.push(
            checkbox(remote_mac)
                .label(tr!(
                    "Usa Anisette su Mac remoto ({})",
                    omnisette::DEFAULT_ANISETTE_URL_V3
                ))
                .on_toggle(Msg::RemoteMac),
        );
        let provider = if remote_mac {
            tr!(
                "Per questo accesso e le firme successive, il servizio remoto riceve l’identificativo del dispositivo e i dati ADI."
            )
        } else {
            tr!(
                "Anisette funziona sul PC. Al primo accesso scarica le librerie da Apple. L’operazione può richiedere alcuni minuti."
            )
        };
        tile(
            form.push(hint(provider)).push(
                row![
                    space::horizontal(),
                    back(),
                    action(tr!("Accedi"), submit, true)
                ]
                .spacing(10),
            ),
        )
    }
    pub(super) fn challenge_view<'a>(&'a self, req: &'a crate::TwoFactorRequest) -> El<'a> {
        let choose = req.method == TwoFactorMethod::ChoosePhone;
        let submit = (self.code.len() == 6).then_some(Msg::Verify);
        let mut form = column![
            tag(tr!("ACCOUNT  /  2FA")).color(CYAN),
            heading(tr!("Verifica l’accesso")),
            hint(if choose {
                tr!("Scegli il numero attendibile su cui ricevere il codice.")
            } else if req.method == TwoFactorMethod::Sms {
                tr!("Inserisci il codice ricevuto via SMS.")
            } else {
                tr!("Inserisci il codice mostrato sul dispositivo Apple.")
            })
        ]
        .spacing(16);
        if !choose {
            form = form.push(
                text_input(tr!("Codice a 6 cifre"), &self.code)
                    .style(input_style)
                    .on_input(Msg::Code)
                    .secure(true)
                    .on_submit_maybe(submit.clone())
                    .padding(12),
            );
        }
        for (index, phone) in req.trusted_phone_numbers.iter().enumerate() {
            form = form.push(
                button(text(if phone.last_two_digits.is_empty() {
                    tr!("Invia SMS al numero attendibile {}", index + 1)
                } else {
                    tr!(
                        "Invia SMS al numero che termina con {}",
                        phone.last_two_digits
                    )
                }))
                .on_press(Msg::Sms(phone.id))
                .style(button::text),
            );
        }
        let mut controls = row![space::horizontal(), back()].spacing(10);
        if !choose {
            controls = controls.push(action(tr!("Verifica"), submit, true));
        }
        tile(form.push(controls))
    }
    pub(super) fn team_view<'a>(&self, names: &'a [String]) -> El<'a> {
        let mut form = column![heading(tr!("Seleziona il team Apple"))].spacing(12);
        for (i, name) in names.iter().enumerate() {
            form = form.push(action(name, Some(Msg::Choose(i)), false).width(Fill));
        }
        tile(form.push(back()))
    }
}
