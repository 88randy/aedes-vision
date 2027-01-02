//! Writes to people by email. Optional: without it, admins copy the links and send them by themselves.

use std::time::Duration;

use aedes_domain::{
    notices::{IncidentNews, News},
    region::Language,
};
use lettre::{
    Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, MultiPart},
};
use sqlx::PgConnection;

use crate::App;

/// Whoever waits on screen for an answer does not wait longer than this.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct Mail {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    site: String,
}

pub struct Letter {
    pub email: String,
    pub name: String,
    pub language: Language,
    pub about: About,
}

pub enum About {
    Invitation {
        organization: String,
        token: String,
    },
    /// To the people who develop the application.
    Team {
        token: String,
    },
    /// Made by an admin.
    Recovery {
        token: String,
    },
    /// Asked by the person.
    Password {
        token: String,
    },
    PasswordChanged,
    /// What happened and nobody saw on the web yet.
    News {
        organization: String,
        news: Vec<News>,
    },
}

#[derive(PartialEq, Eq)]
pub enum Outcome {
    Sent,
    /// It will never be sent, so trying again is useless.
    Refused,
    Later,
}

/// What a letter says, before giving it a form.
struct Words {
    subject: String,
    text: String,
    /// Title, what it says and where to see it.
    items: Vec<(String, String, Option<String>)>,
    button: Option<(&'static str, String)>,
    note: &'static str,
}

impl Mail {
    /// The address of the site comes from the operator and not from a request, which anyone could alter.
    pub fn new(url: &str, from: &str, site: &str, is_strict: bool) -> Result<Self, String> {
        // The errors do not repeat the address, which has the password.
        let is_private = url.starts_with("smtps://") || (url.starts_with("smtp://") && url.ends_with("?tls=required"));
        if is_strict && !is_private {
            return Err("MAIL_URL has to start with smtps:// or end with ?tls=required".to_owned());
        }
        let site = site.trim_end_matches('/');
        if !site.starts_with("https://") && (is_strict || !site.starts_with("http://")) {
            return Err("SITE_URL has to start with https://".to_owned());
        }
        Ok(Self {
            transport: AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
                .map_err(|_| "MAIL_URL is not valid. Special characters of the password go encoded, like %40 for @")?
                .timeout(Some(PATIENCE))
                .build(),
            from: from.parse().map_err(|_| "MAIL_FROM is not an address, like Aedes Vision <avisos@example.org>")?,
            site: site.to_owned(),
        })
    }

    fn write(&self, letter: Letter) -> Result<Message, Box<dyn std::error::Error + Send + Sync>> {
        let to = Mailbox::new(Some(letter.name.clone()), letter.email.parse::<Address>()?);
        let words = self.words(&letter);
        let (plain, html) = (words.plain(&letter), words.html(&letter));
        Ok(Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(words.subject)
            .multipart(MultiPart::alternative_plain_html(plain, html))?)
    }

    fn words(&self, letter: &Letter) -> Words {
        let say = |es, en| letter.language.pick(es, en);
        // After the # so that it never reaches server logs.
        let open = |token: &String| format!("{}/enlace#{token}", self.site);
        match &letter.about {
            About::Invitation { organization, token } => Words {
                subject: format!("{} {organization}", say("Te invitaron a", "You are invited to")),
                text: format!(
                    "{} {organization}.",
                    say("En Aedes Vision ya puedes entrar a", "In Aedes Vision you can now join")
                ),
                items: Vec::new(),
                button: Some((say("Aceptar invitación", "Accept invitation"), open(token))),
                note: say(
                    "El enlace sirve una vez y vence en 7 días. Si no esperabas esta invitación, ignora este correo.",
                    "The link works once and expires in 7 days. If you did not expect this invitation, ignore this email.",
                ),
            },
            About::Team { token } => Words {
                subject: say("Te invitaron al equipo de desarrollo", "You are invited to the development team")
                    .to_owned(),
                text: say(
                    "Ya puedes entrar al equipo de desarrollo de Aedes Vision.",
                    "You can now join the development team of Aedes Vision.",
                )
                .to_owned(),
                items: Vec::new(),
                button: Some((say("Aceptar invitación", "Accept invitation"), open(token))),
                note: say(
                    "El enlace sirve una vez y vence en 7 días. Si no esperabas esta invitación, ignora este correo.",
                    "The link works once and expires in 7 days. If you did not expect this invitation, ignore this email.",
                ),
            },
            About::Recovery { token } => Words {
                subject: say("Recupera tu cuenta", "Recover your account").to_owned(),
                text: say(
                    "Quien administra tu organización creó este enlace para que elijas una contraseña nueva.",
                    "The admin of your organization created this link so you can choose a new password.",
                )
                .to_owned(),
                items: Vec::new(),
                button: Some((say("Elegir contraseña", "Choose password"), open(token))),
                note: say("El enlace sirve una vez y vence en 1 día.", "The link works once and expires in 1 day."),
            },
            About::Password { token } => Words {
                subject: say("Elige una contraseña nueva", "Choose a new password").to_owned(),
                text: say(
                    "Recibimos una solicitud para cambiar tu contraseña de Aedes Vision.",
                    "We received a request to change your password of Aedes Vision.",
                )
                .to_owned(),
                items: Vec::new(),
                button: Some((say("Elegir contraseña", "Choose password"), open(token))),
                note: say(
                    "El enlace sirve una vez y vence en 30 minutos. Si no fuiste tú, ignora este correo: tu contraseña no cambia.",
                    "The link works once and expires in 30 minutes. If it was not you, ignore this email: your password does not change.",
                ),
            },
            About::News { organization, news } => {
                let new = say(
                    if news.len() == 1 { "aviso nuevo" } else { "avisos nuevos" },
                    if news.len() == 1 { "new notice" } else { "new notices" },
                );
                Words {
                    subject: format!("{organization}: {} {new}", news.len()),
                    text: format!("{} {organization}:", say("Esto pasó en", "This happened in")),
                    items: news.iter().map(|news| self.item(news, letter.language)).collect(),
                    button: Some((say("Abrir Aedes Vision", "Open Aedes Vision"), format!("{}/", self.site))),
                    note: say(
                        "Solo escribimos lo que no has visto en la página. Puedes apagar estos correos en Mi cuenta.",
                        "We only write what you have not seen on the page. You can turn these emails off in My account.",
                    ),
                }
            }
            About::PasswordChanged => Words {
                subject: say("Tu contraseña cambió", "Your password changed").to_owned(),
                text: say(
                    "La contraseña de tu cuenta de Aedes Vision acaba de cambiar.",
                    "The password of your Aedes Vision account has just changed.",
                )
                .to_owned(),
                items: Vec::new(),
                button: None,
                note: say(
                    "Si no fuiste tú, avisa de inmediato a quien administra tu organización.",
                    "If it was not you, tell the admin of your organization right away.",
                ),
            },
        }
    }

    fn item(&self, news: &News, language: Language) -> (String, String, Option<String>) {
        match news {
            News::Announced { body } => {
                (language.pick("Equipo de desarrollo", "Development team").to_owned(), body.clone(), None)
            }
            News::Incident { code, person, text, step } => {
                let did = match step {
                    IncidentNews::Reported => language.pick("reportó la incidencia", "reported incident"),
                    IncidentNews::Assigned => language.pick("te asignó la incidencia", "assigned you incident"),
                    IncidentNews::Commented => language.pick("comentó en la incidencia", "commented on incident"),
                    IncidentNews::Closed => language.pick("resolvió la incidencia", "solved incident"),
                    IncidentNews::Reopened => language.pick("volvió a abrir la incidencia", "reopened incident"),
                };
                (format!("{person} {did} {code}"), text.clone(), Some(format!("{}/incidencias/{code}", self.site)))
            }
            News::Heat { center, highest, started_on, ended_on } => {
                let title = language.pick("Calor en", "Heat in");
                let text = if language == Language::Es {
                    format!(
                        "Del {started_on} al {ended_on} la temperatura llegó a {highest:.1} °C. Una medición de \
                         Wolbachia de las semanas que siguen se lee con eso en mente; quizá convenga muestrear otra vez."
                    )
                } else {
                    format!(
                        "From {started_on} to {ended_on} the temperature reached {highest:.1} °C. A Wolbachia \
                         measurement of the weeks that follow is read with that in mind; sampling again may help."
                    )
                };
                (format!("{title} {center}"), text, Some(format!("{}/wolbachia", self.site)))
            }
        }
    }
}

impl Words {
    fn plain(&self, letter: &Letter) -> String {
        let link = self.button.as_ref().map(|(label, url)| format!("{label}:\n{url}\n\n")).unwrap_or_default();
        let item = |(title, text, url): &(String, String, Option<String>)| {
            let url = url.as_ref().map(|url| format!("{url}\n")).unwrap_or_default();
            format!("{title}\n{text}\n{url}\n")
        };
        let items: String = self.items.iter().map(item).collect();
        format!("{} {}:\n\n{}\n\n{items}{link}{}\n", hello(letter), letter.name, self.text, self.note)
    }

    fn html(&self, letter: &Letter) -> String {
        let button = self.button.as_ref().map(|(label, url)| {
            format!(
                "<p style=\"margin:28px 0\"><a href=\"{}\" style=\"display:inline-block;padding:12px 20px;\
                 border-radius:8px;background:#1d4ed8;color:#ffffff;font-weight:600;text-decoration:none\">{}</a></p>",
                escape(url),
                escape(label)
            )
        });
        let item = |(title, text, url): &(String, String, Option<String>)| {
            let title = match url {
                Some(url) => format!("<a href=\"{}\" style=\"color:#1d4ed8\">{}</a>", escape(url), escape(title)),
                None => escape(title),
            };
            format!(
                "<div style=\"padding:12px 0;border-top:1px solid #e2e8f0\"><strong>{title}</strong>\
                 <div style=\"white-space:pre-line\">{}</div></div>",
                escape(text)
            )
        };
        let items: String = self.items.iter().map(item).collect();
        format!(
            "<!doctype html><html lang=\"{}\"><meta charset=\"utf-8\">\
             <body style=\"margin:0;padding:32px 16px;background:#f8fafc;color:#0b1324;\
             font:16px/1.5 system-ui,-apple-system,'Segoe UI',Roboto,sans-serif\">\
             <div style=\"max-width:480px;margin:0 auto;padding:32px;background:#ffffff;border:1px solid #e2e8f0;\
             border-radius:12px\"><p style=\"margin:0 0 24px;font-weight:700\">Aedes Vision</p>\
             <h1 style=\"margin:0 0 16px;font-size:20px;line-height:1.3\">{}</h1><p>{} {}:</p><p>{}</p>{items}{}\
             <p style=\"margin:0;font-size:14px;color:#475569\">{}</p></div></body></html>",
            letter.language.as_str(),
            escape(&self.subject),
            hello(letter),
            escape(&letter.name),
            escape(&self.text),
            button.unwrap_or_default(),
            escape(self.note),
        )
    }
}

fn hello(letter: &Letter) -> &'static str {
    letter.language.pick("Hola", "Hello")
}

/// Names are written by people, so they cannot bring their own HTML.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

impl App {
    pub(crate) fn writes_letters(&self) -> bool {
        self.mail.is_some()
    }

    /// Whether the mail service took it. After saving, because a letter cannot come back.
    pub(crate) async fn write_to(&self, letter: Letter) -> bool {
        self.post(letter).await == Outcome::Sent
    }

    pub(crate) async fn post(&self, letter: Letter) -> Outcome {
        let Some(mail) = &self.mail else { return Outcome::Later };
        let written = match mail.write(letter) {
            Ok(written) => written,
            Err(error) => {
                tracing::error!(%error, "a letter could not be written");
                return Outcome::Refused;
            }
        };
        match tokio::time::timeout(PATIENCE, mail.transport.send(written)).await {
            Ok(Ok(_)) => Outcome::Sent,
            Ok(Err(error)) => {
                tracing::error!(%error, "a letter was not sent");
                if error.is_permanent() { Outcome::Refused } else { Outcome::Later }
            }
            Err(_) => {
                tracing::error!("the mail service does not answer");
                Outcome::Later
            }
        }
    }

    pub(crate) fn tell_password_changed(&self, email: &str, name: &str, language: Language) {
        let (email, name) = (email.to_owned(), name.to_owned());
        self.write_later(Letter { email, name, language, about: About::PasswordChanged });
    }

    /// Nobody waits for it.
    pub(crate) fn write_later(&self, letter: Letter) {
        if self.writes_letters() {
            let app = self.clone();
            tokio::spawn(async move { app.write_to(letter).await });
        }
    }
}

/// How an organization is called and the language it speaks.
pub(crate) async fn heading(conn: &mut PgConnection) -> sqlx::Result<(String, Language)> {
    let (name, language): (String, String) =
        sqlx::query_as("select name, language from organization where organization_id = app_organization_id()")
            .fetch_one(conn)
            .await?;
    Ok((name, Language::parse(&language).unwrap_or_default()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const FROM: &str = "Aedes Vision <avisos@example.test>";
    const SITE: &str = "https://aedes.example.test/";

    #[tokio::test]
    async fn passwords_never_travel_in_the_open_in_production() {
        for good in ["smtps://ana:a%40b@mail.example.test", "smtp://mail.example.test:587?tls=required"] {
            assert!(Mail::new(good, FROM, SITE, true).is_ok(), "{good}");
        }
        for bad in
            ["smtp://mail.example.test", "smtp://mail.example.test?tls=opportunistic", "https://mail.example.test"]
        {
            assert!(Mail::new(bad, FROM, SITE, true).is_err(), "{bad}");
        }
        assert!(Mail::new("smtp://localhost:1025", FROM, "http://localhost:8080", false).is_ok());
        assert!(Mail::new("smtps://localhost", FROM, "http://localhost:8080", true).is_err());
        assert!(Mail::new("smtps://localhost", "nobody", SITE, true).is_err());
    }

    #[tokio::test]
    async fn a_name_cannot_bring_html_or_other_headers() {
        let mail = Mail::new("smtp://localhost", FROM, SITE, false).unwrap();
        let letter = Letter {
            email: "ana@example.test".into(),
            name: "<b>Ana</b>\r\nBcc: all@example.test".into(),
            language: Language::En,
            about: About::Password { token: "me.abc".into() },
        };
        let html = mail.words(&letter).html(&letter);
        assert!(html.contains("&lt;b&gt;Ana") && !html.contains("<b>"));
        assert!(html.contains("https://aedes.example.test/enlace#me.abc"));
        let sent = mail.write(letter).unwrap();
        assert_eq!(sent.envelope().to().len(), 1);
        let text = String::from_utf8(sent.formatted()).unwrap();
        let headers = text.split_once("\r\n\r\n").unwrap().0;
        assert!(!headers.lines().any(|line| line.starts_with("Bcc")), "{headers}");
    }
}
