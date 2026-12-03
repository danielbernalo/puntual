//! Tray icon and menu (spec S12). The text comes from [`tray_text`], a pure
//! function of the engine snapshot, so it can be tested without a tray.
//!
//! Linux tray hosts (AppIndicator) ignore the tooltip and left clicks; the
//! disabled status line at the top of the menu shows the same text there.

use std::sync::Arc;

use chrono::NaiveDate;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use super::Desktop;
use super::session::{self, ProviderLoad, SessionState};
use crate::application::engine::{
    DayKind, EntryStatus, ErrorKind, NOTIFICATION_TITLE, SignNowOutcome, StatusSnapshot,
};
use crate::domain::planner::SignKind;
use crate::ports::Notifier;

const TRAY_ID: &str = "puntual";
const STATUS_ID: &str = "status";
const SIGN_NOW_ID: &str = "sign-now";
const PAUSE_ID: &str = "pause";
const OPEN_ID: &str = "open";
const QUIT_ID: &str = "quit";

/// Everything the tray shows for one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayText {
    /// e.g. "Puntual · Próxima: Salida 17:05 · Modo prueba".
    pub tooltip: String,
    /// The disabled first menu line: the tooltip without the app name.
    pub status: String,
    /// "Pausar hoy" or "Reanudar".
    pub pause_label: &'static str,
    /// "Fichar ahora" needs a session.
    pub can_sign: bool,
}

/// The tray text for `snapshot`, with `today` the local date.
pub fn tray_text(snapshot: &StatusSnapshot, session: SessionState, today: NaiveDate) -> TrayText {
    let paused = snapshot.paused_on == Some(today);
    let mut parts = vec![headline(snapshot, session, today, paused)];
    if snapshot.dry_run {
        parts.push("Modo prueba".to_string());
    }
    match snapshot.pending_count {
        0 => {}
        1 => parts.push("1 decisión pendiente".to_string()),
        n => parts.push(format!("{n} decisiones pendientes")),
    }
    let status = parts.join(" · ");
    TrayText {
        tooltip: format!("{NOTIFICATION_TITLE} · {status}"),
        status,
        pause_label: if paused { "Reanudar" } else { "Pausar hoy" },
        can_sign: session == SessionState::Ready,
    }
}

const CHECKING: &str = "Comprobando…";

/// The most important thing to say, most urgent first.
fn headline(
    snapshot: &StatusSnapshot,
    session: SessionState,
    today: NaiveDate,
    paused: bool,
) -> String {
    let fixed = match session {
        SessionState::Missing => Some("Sin sesión"),
        SessionState::KeychainUnavailable => Some("Llavero no disponible"),
        SessionState::Unknown => Some(CHECKING),
        SessionState::Ready if snapshot.session_expired => Some("Sesión caducada"),
        SessionState::Ready if paused => Some("Pausado hoy"),
        SessionState::Ready => snapshot.last_error.map(|error| match error {
            ErrorKind::SessionExpired => "Sesión caducada",
            ErrorKind::Network => "Sin conexión con Woffu",
            ErrorKind::Unexpected => "Respuesta inesperada de Woffu",
            ErrorKind::Storage => "No se puede guardar el estado",
            ErrorKind::SignRejected => "Woffu rechaza los fichajes",
        }),
    };
    if let Some(fixed) = fixed {
        return fixed.to_string();
    }
    let day = match (snapshot.date, snapshot.day) {
        (Some(date), Some(day)) if date == today => day,
        _ => return CHECKING.to_string(),
    };
    let non_working = match day {
        DayKind::Working => None,
        DayKind::Weekend => Some("Fin de semana"),
        DayKind::Holiday => Some("Festivo"),
        DayKind::Vacation => Some("Vacaciones"),
        DayKind::Absence => Some("Ausencia"),
        DayKind::CompanyEvent => Some("Evento de empresa"),
        DayKind::Unknown => Some("Calendario no disponible"),
    };
    if let Some(non_working) = non_working {
        return non_working.to_string();
    }
    let Some(next) = &snapshot.next_sign else {
        return "Jornada completa".to_string();
    };
    let kind = match next.kind {
        SignKind::In => "Entrada",
        SignKind::Out => "Salida",
    };
    let prefix = match next.status {
        EntryStatus::Unconfirmed => "Sin confirmar",
        EntryStatus::Rejected => "Rechazada",
        _ => "Próxima",
    };
    format!("{prefix}: {kind} {}", next.planned.format("%H:%M"))
}

/// Shown when "Fichar ahora" is refused because a cycle or a resolution holds
/// the signing lock. Keep it identical to `signNowMessage("busy")` in the UI.
const BUSY_MESSAGE: &str = "Puntual está comprobando tus fichajes, inténtalo en unos segundos";

/// Feedback for "Fichar ahora" that the engine does not notify itself.
pub fn sign_now_message(outcome: SignNowOutcome) -> Option<&'static str> {
    match outcome {
        SignNowOutcome::Busy => Some(BUSY_MESSAGE),
        SignNowOutcome::Failed { error } => match error {
            ErrorKind::Network => Some("No se ha podido fichar: no hay conexión con Woffu."),
            ErrorKind::Unexpected => {
                Some("No se ha podido fichar: Woffu ha respondido de forma inesperada.")
            }
            ErrorKind::Storage => Some("No se ha podido fichar: no se puede guardar el estado."),
            ErrorKind::SignRejected => Some(
                "No se ha podido fichar: Woffu ha rechazado el fichaje. Comprueba en Woffu si puedes fichar desde este equipo.",
            ),
            ErrorKind::SessionExpired => None,
        },
        SignNowOutcome::Signed { .. }
        | SignNowOutcome::WouldSign { .. }
        | SignNowOutcome::Unconfirmed { .. } => None,
    }
}

/// Menu items whose text follows the status.
struct TrayMenu {
    status: MenuItem<Wry>,
    sign_now: MenuItem<Wry>,
    pause: MenuItem<Wry>,
}

pub fn create(app: &AppHandle, desktop: &Desktop) -> tauri::Result<()> {
    let text = current_text(desktop);
    let status = MenuItem::with_id(app, STATUS_ID, &text.status, false, None::<&str>)?;
    let sign_now = MenuItem::with_id(
        app,
        SIGN_NOW_ID,
        "Fichar ahora",
        text.can_sign,
        None::<&str>,
    )?;
    let pause = MenuItem::with_id(app, PAUSE_ID, text.pause_label, true, None::<&str>)?;
    let open = MenuItem::with_id(app, OPEN_ID, "Abrir Puntual", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT_ID, "Salir", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &PredefinedMenuItem::separator(app)?,
            &sign_now,
            &pause,
            &PredefinedMenuItem::separator(app)?,
            &open,
            &quit,
        ],
    )?;

    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(&text.tooltip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(on_tray_icon_event);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.manage(TrayMenu {
        status,
        sign_now,
        pause,
    });
    Ok(())
}

/// Updates the tooltip and the menu to the current status.
pub fn refresh(app: &AppHandle, desktop: &Desktop) {
    let text = current_text(desktop);
    if let Some(menu) = app.try_state::<TrayMenu>() {
        let _ = menu.status.set_text(&text.status);
        let _ = menu.sign_now.set_enabled(text.can_sign);
        let _ = menu.pause.set_text(text.pause_label);
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(&text.tooltip));
    }
}

fn current_text(desktop: &Desktop) -> TrayText {
    tray_text(
        &desktop.engine.snapshot(),
        desktop.session(),
        super::now().date(),
    )
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        SIGN_NOW_ID => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { sign_now(&app).await });
        }
        PAUSE_ID => {
            let desktop = desktop(app);
            let now = super::now();
            let paused = desktop.engine.settings().is_paused(now.date());
            super::set_paused_today(app, &desktop, !paused);
        }
        OPEN_ID => super::show_main_window(app),
        QUIT_ID => app.exit(0),
        _ => {}
    }
}

fn on_tray_icon_event(tray: &TrayIcon, event: TrayIconEvent) {
    if let TrayIconEvent::Click {
        button: MouseButton::Left,
        button_state: MouseButtonState::Up,
        ..
    } = event
    {
        super::toggle_main_window(tray.app_handle());
    }
}

async fn sign_now(app: &AppHandle) {
    let desktop = desktop(app);
    let load = session::load_provider().await;
    desktop.set_session(load.state());
    let message = match load {
        ProviderLoad::Ready(provider) => {
            sign_now_message(desktop.engine.sign_now(&provider, super::now()).await)
        }
        ProviderLoad::Missing => Some("Inicia sesión en Woffu desde Puntual para fichar."),
        ProviderLoad::KeychainUnavailable => {
            Some("No se puede leer la sesión del llavero del sistema.")
        }
    };
    if let Some(message) = message
        && let Err(error) = desktop
            .engine
            .notifier()
            .notify(NOTIFICATION_TITLE, message)
    {
        eprintln!("puntual: {error}");
    }
    super::status_changed(app, &desktop);
}

fn desktop(app: &AppHandle) -> Arc<Desktop> {
    Arc::clone(app.state::<Arc<Desktop>>().inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::engine::PlanEntry;
    use chrono::NaiveDateTime;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    }

    fn at(h: u32, m: u32) -> NaiveDateTime {
        today().and_hms_opt(h, m, 0).unwrap()
    }

    fn entry(kind: SignKind, h: u32, m: u32, status: EntryStatus) -> PlanEntry {
        PlanEntry {
            kind,
            theoretical: at(h, 0),
            planned: at(h, m),
            status,
        }
    }

    /// A working day checked at 09:00 with the entry done.
    fn working() -> StatusSnapshot {
        let plan = vec![
            entry(SignKind::In, 8, 0, EntryStatus::Done),
            entry(SignKind::Out, 17, 5, EntryStatus::Planned),
        ];
        StatusSnapshot {
            date: Some(today()),
            checked_at: Some(at(9, 0)),
            day: Some(DayKind::Working),
            day_names: Vec::new(),
            next_sign: Some(plan[1].clone()),
            plan,
            woffu_signs: Vec::new(),
            theoretical_minutes: Some(480),
            pending: Vec::new(),
            pending_count: 0,
            paused: false,
            paused_on: None,
            dry_run: false,
            session_expired: false,
            last_error: None,
        }
    }

    fn text(snapshot: &StatusSnapshot) -> TrayText {
        tray_text(snapshot, SessionState::Ready, today())
    }

    #[test]
    fn shows_the_next_sign() {
        assert_eq!(
            text(&working()),
            TrayText {
                tooltip: "Puntual · Próxima: Salida 17:05".into(),
                status: "Próxima: Salida 17:05".into(),
                pause_label: "Pausar hoy",
                can_sign: true,
            }
        );
    }

    #[test]
    fn adds_dry_run_and_pending_decisions() {
        let mut snapshot = working();
        snapshot.dry_run = true;
        snapshot.pending_count = 1;
        assert_eq!(
            text(&snapshot).tooltip,
            "Puntual · Próxima: Salida 17:05 · Modo prueba · 1 decisión pendiente"
        );
        snapshot.pending_count = 3;
        assert_eq!(
            text(&snapshot).status,
            "Próxima: Salida 17:05 · Modo prueba · 3 decisiones pendientes"
        );
    }

    #[test]
    fn shows_an_unconfirmed_next_sign_and_a_complete_day() {
        let mut snapshot = working();
        snapshot.next_sign = Some(entry(SignKind::Out, 17, 5, EntryStatus::Unconfirmed));
        assert_eq!(text(&snapshot).status, "Sin confirmar: Salida 17:05");
        snapshot.next_sign = Some(entry(SignKind::Out, 17, 5, EntryStatus::Rejected));
        assert_eq!(text(&snapshot).status, "Rechazada: Salida 17:05");
        snapshot.next_sign = None;
        assert_eq!(text(&snapshot).status, "Jornada completa");
    }

    #[test]
    fn paused_today_offers_to_resume() {
        let mut snapshot = working();
        snapshot.paused_on = Some(today());
        let paused = text(&snapshot);
        assert_eq!(paused.tooltip, "Puntual · Pausado hoy");
        assert_eq!(paused.pause_label, "Reanudar");

        // A pause left over from another day is not a pause today.
        snapshot.paused_on = today().pred_opt();
        let resumed = text(&snapshot);
        assert_eq!(resumed.status, "Próxima: Salida 17:05");
        assert_eq!(resumed.pause_label, "Pausar hoy");
    }

    #[test]
    fn session_problems_come_first() {
        let mut snapshot = working();
        snapshot.dry_run = true;
        let missing = tray_text(&snapshot, SessionState::Missing, today());
        assert_eq!(missing.tooltip, "Puntual · Sin sesión · Modo prueba");
        assert!(!missing.can_sign);
        let keychain = tray_text(&snapshot, SessionState::KeychainUnavailable, today());
        assert_eq!(keychain.status, "Llavero no disponible · Modo prueba");
        assert!(!keychain.can_sign);

        snapshot.dry_run = false;
        snapshot.session_expired = true;
        let expired = text(&snapshot);
        assert_eq!(expired.status, "Sesión caducada");
        assert!(expired.can_sign);
    }

    #[test]
    fn errors_replace_a_stale_plan() {
        let mut snapshot = working();
        snapshot.last_error = Some(ErrorKind::Network);
        assert_eq!(text(&snapshot).status, "Sin conexión con Woffu");
        snapshot.last_error = Some(ErrorKind::Unexpected);
        assert_eq!(text(&snapshot).status, "Respuesta inesperada de Woffu");
        snapshot.last_error = Some(ErrorKind::Storage);
        assert_eq!(text(&snapshot).status, "No se puede guardar el estado");
        snapshot.last_error = Some(ErrorKind::SignRejected);
        assert_eq!(text(&snapshot).status, "Woffu rechaza los fichajes");
    }

    #[test]
    fn names_non_working_days() {
        let mut snapshot = working();
        snapshot.plan.clear();
        snapshot.next_sign = None;
        for (day, status) in [
            (DayKind::Weekend, "Fin de semana"),
            (DayKind::Holiday, "Festivo"),
            (DayKind::Vacation, "Vacaciones"),
            (DayKind::Absence, "Ausencia"),
            (DayKind::CompanyEvent, "Evento de empresa"),
            (DayKind::Unknown, "Calendario no disponible"),
        ] {
            snapshot.day = Some(day);
            assert_eq!(text(&snapshot).status, status, "{day:?}");
        }
    }

    #[test]
    fn waits_for_the_first_check_of_the_day() {
        let mut snapshot = working();
        snapshot.date = today().pred_opt();
        assert_eq!(text(&snapshot).status, "Comprobando…");
        assert_eq!(
            tray_text(&working(), SessionState::Unknown, today()).status,
            "Comprobando…"
        );
    }

    #[test]
    fn sign_now_feedback_covers_what_the_engine_does_not_notify() {
        assert_eq!(
            sign_now_message(SignNowOutcome::Busy),
            Some("Puntual está comprobando tus fichajes, inténtalo en unos segundos")
        );
        assert_eq!(
            sign_now_message(SignNowOutcome::Failed {
                error: ErrorKind::Network
            }),
            Some("No se ha podido fichar: no hay conexión con Woffu.")
        );
        assert_eq!(
            sign_now_message(SignNowOutcome::Failed {
                error: ErrorKind::Unexpected
            }),
            Some("No se ha podido fichar: Woffu ha respondido de forma inesperada.")
        );
        assert_eq!(
            sign_now_message(SignNowOutcome::Failed {
                error: ErrorKind::Storage
            }),
            Some("No se ha podido fichar: no se puede guardar el estado.")
        );
        assert_eq!(
            sign_now_message(SignNowOutcome::Failed {
                error: ErrorKind::SignRejected
            }),
            Some(
                "No se ha podido fichar: Woffu ha rechazado el fichaje. Comprueba en Woffu si puedes fichar desde este equipo."
            )
        );
        // The engine already notified these.
        for outcome in [
            SignNowOutcome::Failed {
                error: ErrorKind::SessionExpired,
            },
            SignNowOutcome::Signed {
                kind: SignKind::In,
                at: at(8, 0),
            },
            SignNowOutcome::WouldSign { kind: SignKind::In },
            SignNowOutcome::Unconfirmed { kind: SignKind::In },
        ] {
            assert_eq!(sign_now_message(outcome), None, "{outcome:?}");
        }
    }
}
