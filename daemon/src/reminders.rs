//! Recordatorios opt-in de pausa y de hidratación (vasak-health-service#4).
//!
//! Apagados por omisión. Prendidos, el servicio avisa de hacer una pausa, o de
//! tomar agua, cada tanto tiempo *activo* de pantalla —desbloqueada y sin
//! inactividad, que es lo único que este demonio sabe sin mirar el compositor—.
//! Una franja horaria opcional (`reminders_window`) limita los dos tipos a un
//! rango de horas locales.
//!
//! Los tres follow-ups del v1 ya están los tres: distinguir agua de pausa, la
//! franja horaria y respetar «no molestar» / pantalla completa / modo juego. De
//! este último, la mitad del demonio está acá —[`should_fire`] calla los cuatro
//! avisos cuando el escritorio empuja la inhibición por `SetInhibited`—; la otra
//! mitad es que el escritorio combine esos tres estados y los empuje, igual que
//! ya empuja la aplicación enfocada, el bloqueo y la inactividad (queda del lado
//! del escritorio, su propio issue).
//!
//! El aviso lo manda el propio demonio por `org.freedesktop.Notifications`: es
//! una llamada de D-Bus, sin ventana, así que no rompe que el servicio no dibuje
//! nada —no es un informe, es un aviso del momento—.

use std::collections::HashMap;
use std::time::Duration;

use crate::config;

/// Cada cuánto tiempo activo avisa cada tipo, por omisión, al prenderlo.
const DEFAULT_BREAK_MINUTES: u64 = 50;
const DEFAULT_HYDRATION_MINUTES: u64 = 30;
/// Descanso visual: la regla 20-20-20 (cada 20 minutos, mirar 20 segundos algo a
/// 20 pies); de ahí el intervalo por omisión.
const DEFAULT_EYE_REST_MINUTES: u64 = 20;
const DEFAULT_POSTURE_MINUTES: u64 = 30;

/// La franja por omisión: todo el día, sin restricción.
const DEFAULT_WINDOW: Window = Window {
    from_hour: 0,
    to_hour: 24,
};

/// La configuración de un recordatorio, leída de `vasak.conf`. Vale igual para la
/// pausa y para la hidratación, que tienen la misma forma.
#[derive(Debug, Clone, PartialEq)]
pub struct ReminderConfig {
    pub enabled: bool,
    pub every: Duration,
}

/// Nombre histórico de la configuración de los recordatorios de pausa.
pub type BreakReminders = ReminderConfig;

/// Lee una sección de recordatorios de `vasak.conf` (`break_reminders` o
/// `hydration_reminders`): `enabled` (apagado si falta) y `every_minutes`
/// (`default_minutes` si falta o es inválido; cero no avisa nunca). Un archivo
/// ilegible o sin la sección deja el recordatorio apagado.
fn reminders_from_json(content: &str, section: &str, default_minutes: u64) -> ReminderConfig {
    let section = serde_json::from_str::<serde_json::Value>(content)
        .ok()
        .and_then(|cfg| cfg.get(section).cloned());
    let enabled = section
        .as_ref()
        .and_then(|s| s.get("enabled"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let minutes = section
        .as_ref()
        .and_then(|s| s.get("every_minutes"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(default_minutes);
    ReminderConfig {
        enabled,
        every: Duration::from_secs(minutes * 60),
    }
}

/// Configuración de los recordatorios de pausa (sección `break_reminders`).
pub fn break_reminders_from_json(content: &str) -> ReminderConfig {
    reminders_from_json(content, "break_reminders", DEFAULT_BREAK_MINUTES)
}

/// Configuración de los recordatorios de hidratación (sección `hydration_reminders`).
pub fn hydration_reminders_from_json(content: &str) -> ReminderConfig {
    reminders_from_json(content, "hydration_reminders", DEFAULT_HYDRATION_MINUTES)
}

/// Configuración de los recordatorios de descanso visual (sección `eye_rest_reminders`).
pub fn eye_rest_reminders_from_json(content: &str) -> ReminderConfig {
    reminders_from_json(content, "eye_rest_reminders", DEFAULT_EYE_REST_MINUTES)
}

/// Configuración de los recordatorios de postura (sección `posture_reminders`).
pub fn posture_reminders_from_json(content: &str) -> ReminderConfig {
    reminders_from_json(content, "posture_reminders", DEFAULT_POSTURE_MINUTES)
}

/// Lee `vasak.conf` y lo parsea con `parse`; si el archivo no se puede leer,
/// devuelve el recordatorio apagado con su intervalo por omisión.
fn read_reminders(parse: impl Fn(&str) -> ReminderConfig, default_minutes: u64) -> ReminderConfig {
    config::config_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|content| parse(&content))
        .unwrap_or_else(|| ReminderConfig {
            enabled: false,
            every: Duration::from_secs(default_minutes * 60),
        })
}

/// Configuración de los recordatorios de pausa, leída de `vasak.conf`.
pub fn read_break_reminders() -> ReminderConfig {
    read_reminders(break_reminders_from_json, DEFAULT_BREAK_MINUTES)
}

/// Configuración de los recordatorios de hidratación, leída de `vasak.conf`.
pub fn read_hydration_reminders() -> ReminderConfig {
    read_reminders(hydration_reminders_from_json, DEFAULT_HYDRATION_MINUTES)
}

/// Configuración de los recordatorios de descanso visual, leída de `vasak.conf`.
pub fn read_eye_rest_reminders() -> ReminderConfig {
    read_reminders(eye_rest_reminders_from_json, DEFAULT_EYE_REST_MINUTES)
}

/// Configuración de los recordatorios de postura, leída de `vasak.conf`.
pub fn read_posture_reminders() -> ReminderConfig {
    read_reminders(posture_reminders_from_json, DEFAULT_POSTURE_MINUTES)
}

/// Una franja horaria `[from_hour, to_hour)` en horas locales (0–24). Fuera de
/// ella no se avisa. Se aplica a los dos tipos de recordatorio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub from_hour: u32,
    pub to_hour: u32,
}

impl Default for Window {
    fn default() -> Self {
        DEFAULT_WINDOW
    }
}

/// Lee la sección `reminders_window` de `vasak.conf`: `from_hour`/`to_hour`
/// (0–24, acotados a ese rango). Sin la sección, la franja es todo el día.
pub fn window_from_json(content: &str) -> Window {
    let section = serde_json::from_str::<serde_json::Value>(content)
        .ok()
        .and_then(|cfg| cfg.get("reminders_window").cloned());
    let hour = |key: &str, default: u32| {
        section
            .as_ref()
            .and_then(|s| s.get(key))
            .and_then(serde_json::Value::as_u64)
            .map(|h| h.min(24) as u32)
            .unwrap_or(default)
    };
    Window {
        from_hour: hour("from_hour", DEFAULT_WINDOW.from_hour),
        to_hour: hour("to_hour", DEFAULT_WINDOW.to_hour),
    }
}

/// Lee `vasak.conf` y devuelve la franja horaria de los recordatorios; todo el
/// día si el archivo no se puede leer.
pub fn read_reminder_window() -> Window {
    config::config_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|content| window_from_json(&content))
        .unwrap_or_default()
}

/// Dice si `hour` (0–23, hora local) cae dentro de la franja `[from_hour,
/// to_hour)`. Si la franja cruza medianoche (`from_hour > to_hour`, p. ej. 22→6)
/// cubre `[from, 24) ∪ [0, to)`. Con los dos extremos iguales no hay restricción,
/// para no silenciar todos los avisos por una franja vacía. Pura: toma la hora
/// como parámetro para poder probarla sin reloj.
pub fn within_window(hour: u32, window: &Window) -> bool {
    let Window { from_hour, to_hour } = *window;
    if from_hour == to_hour {
        return true;
    }
    if from_hour < to_hour {
        hour >= from_hour && hour < to_hour
    } else {
        hour >= from_hour || hour < to_hour
    }
}

/// Si un recordatorio se muestra en esta vuelta: tiene que haber llegado a su
/// intervalo (`due`), caer dentro de la franja horaria (`in_window`) y no estar
/// inhibido (`inhibited`: no molestar, pantalla completa o modo juego,
/// vasak-health-service#4). Vale igual para los cuatro tipos. Pura: separa la
/// decisión de mostrar del acumulado y del envío por D-Bus, para fijarla en una
/// prueba sin reloj ni bus. Un aviso que cae fuera de la franja o bajo
/// inhibición se descarta, no se encola: el contador ya se reinició en `due`,
/// así que al volver la franja —o al salir de la inhibición— no se dispara una
/// ráfaga de avisos atrasados.
pub fn should_fire(due: bool, in_window: bool, inhibited: bool) -> bool {
    due && in_window && !inhibited
}

/// Acumula tiempo activo de pantalla y dice cuándo toca avisar.
#[derive(Default)]
pub struct BreakReminder {
    accumulated: Duration,
}

impl BreakReminder {
    /// Suma `dt` de tiempo activo. Devuelve `true` (y reinicia la cuenta) cuando
    /// el acumulado alcanza `every`. Con `every` en cero no avisa nunca y la
    /// cuenta queda en cero.
    pub fn add_active(&mut self, dt: Duration, every: Duration) -> bool {
        if every.is_zero() {
            self.accumulated = Duration::ZERO;
            return false;
        }
        self.accumulated += dt;
        if self.accumulated >= every {
            self.accumulated = Duration::ZERO;
            true
        } else {
            false
        }
    }

    /// Reinicia la cuenta: al apagar los recordatorios no se arrastra lo
    /// acumulado hasta la próxima vez que se los prenda.
    pub fn reset(&mut self) {
        self.accumulated = Duration::ZERO;
    }

    /// Una vuelta del temporizador: si están prendidos y la persona está activa,
    /// suma `step` y dice si toca avisar; apagados, reinicia la cuenta para no
    /// arrastrarla. Es lo que decide el bucle, apartado acá para poder probarlo
    /// sin el reloj ni el D-Bus.
    pub fn due(&mut self, config: &BreakReminders, active: bool, step: Duration) -> bool {
        if !config.enabled {
            self.reset();
            return false;
        }
        active && self.add_active(step, config.every)
    }
}

/// La configuración de los cuatro recordatorios en una vuelta, leída de
/// `vasak.conf`. Se relee cada vuelta —barato una vez por minuto— para que un
/// cambio desde Configuración haga efecto sin reiniciar.
pub struct Configs {
    pub break_: ReminderConfig,
    pub hydration: ReminderConfig,
    pub eye_rest: ReminderConfig,
    pub posture: ReminderConfig,
}

impl Configs {
    /// Relee las cuatro secciones de `vasak.conf`.
    pub fn read() -> Self {
        Self {
            break_: read_break_reminders(),
            hydration: read_hydration_reminders(),
            eye_rest: read_eye_rest_reminders(),
            posture: read_posture_reminders(),
        }
    }
}

/// Qué recordatorios avisan en una vuelta.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Fired {
    pub break_: bool,
    pub hydration: bool,
    pub eye_rest: bool,
    pub posture: bool,
}

/// Los cuatro recordatorios con su acumulado de tiempo activo.
#[derive(Default)]
pub struct Reminders {
    break_: BreakReminder,
    hydration: BreakReminder,
    eye_rest: BreakReminder,
    posture: BreakReminder,
}

impl Reminders {
    /// Una vuelta del temporizador: suma `step` de tiempo activo a los cuatro
    /// tipos y dice cuáles avisan. Un aviso se muestra sólo si llegó a su
    /// intervalo, cae en la franja (`in_window`) y no hay inhibición (no
    /// molestar / pantalla completa / modo juego). Toda la decisión del bucle
    /// vive acá para poder probarla sin reloj, temporizador ni D-Bus.
    pub fn tick(
        &mut self,
        configs: &Configs,
        active: bool,
        in_window: bool,
        inhibited: bool,
        step: Duration,
    ) -> Fired {
        let gate = |fired: bool| should_fire(fired, in_window, inhibited);
        Fired {
            break_: gate(self.break_.due(&configs.break_, active, step)),
            hydration: gate(self.hydration.due(&configs.hydration, active, step)),
            eye_rest: gate(self.eye_rest.due(&configs.eye_rest, active, step)),
            posture: gate(self.posture.due(&configs.posture, active, step)),
        }
    }
}

/// Manda el aviso de pausa por `org.freedesktop.Notifications`. Si no hay un
/// servicio de notificaciones, se registra y se sigue: un recordatorio que no se
/// pudo mostrar no tiene que voltear el demonio.
/// El texto de un aviso: ícono del tema, título y cuerpo. Es puro para fijar en
/// una prueba qué dice cada recordatorio sin levantar un bus.
pub struct Notification {
    pub icon: &'static str,
    pub summary: &'static str,
    pub body: &'static str,
}

/// El aviso de pausa.
pub fn break_notification() -> Notification {
    Notification {
        icon: "appointment-soon",
        summary: "Hora de una pausa",
        body: "Estirá un poco, tomá agua y descansá la vista de la pantalla.",
    }
}

/// El aviso de hidratación. Ícono de gotas (freedesktop `weather-showers`); si el
/// tema no lo trae, el aviso se muestra igual sin ícono.
pub fn hydration_notification() -> Notification {
    Notification {
        icon: "weather-showers",
        summary: "Hora de tomar agua",
        body: "Tomá un vaso de agua para mantenerte hidratado.",
    }
}

/// El aviso de descanso visual (regla 20-20-20). Ícono de ojo del tema
/// (freedesktop `eye`); si el tema no lo trae, el aviso se muestra sin ícono.
pub fn eye_rest_notification() -> Notification {
    Notification {
        icon: "eye",
        summary: "Descansá la vista",
        body: "Mirá durante 20 segundos algo lejano para relajar los ojos.",
    }
}

/// El aviso de postura. Ícono genérico de persona del tema (freedesktop
/// `user-info`); si el tema no lo trae, el aviso se muestra sin ícono.
pub fn posture_notification() -> Notification {
    Notification {
        icon: "user-info",
        summary: "Corregí la postura",
        body: "Enderezá la espalda y relajá los hombros frente a la pantalla.",
    }
}

/// Manda un aviso por `org.freedesktop.Notifications`. Si no hay un servicio de
/// notificaciones, se registra y se sigue: un aviso que no se pudo mostrar no
/// tiene que voltear el demonio. Lo comparten los recordatorios y las metas
/// (vasak-health-service#13), que arman su texto por su cuenta.
pub(crate) async fn send_notification(
    connection: &zbus::Connection,
    icon: &str,
    summary: &str,
    body: &str,
) {
    // Notify(app_name, replaces_id, app_icon, summary, body, actions, hints,
    // expire_timeout): sin acciones ni pistas, y expiración en -1 que la decide
    // el servicio. Se llama el método crudo para no armar un proxy de un solo uso.
    let hints: HashMap<&str, zbus::zvariant::Value> = HashMap::new();
    let aviso = connection
        .call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(
                "VasakOS",
                0u32,
                icon,
                summary,
                body,
                Vec::<&str>::new(),
                hints,
                -1i32,
            ),
        )
        .await;
    if let Err(error) = aviso {
        tracing::warn!("no se pudo mostrar el aviso: {error}");
    }
}

async fn notify(connection: &zbus::Connection, n: Notification) {
    send_notification(connection, n.icon, n.summary, n.body).await;
}

pub async fn notify_break(connection: &zbus::Connection) {
    notify(connection, break_notification()).await
}

/// Manda el aviso de hidratación por `org.freedesktop.Notifications`, igual que
/// [`notify_break`]: si no hay un servicio de notificaciones, se registra y se
/// sigue.
pub async fn notify_hydration(connection: &zbus::Connection) {
    notify(connection, hydration_notification()).await
}

/// Manda el aviso de descanso visual, igual que [`notify_break`].
pub async fn notify_eye_rest(connection: &zbus::Connection) {
    notify(connection, eye_rest_notification()).await
}

/// Manda el aviso de postura, igual que [`notify_break`].
pub async fn notify_posture(connection: &zbus::Connection) {
    notify(connection, posture_notification()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn cada_aviso_tiene_su_texto_y_su_icono() {
        let pausa = break_notification();
        assert_eq!(pausa.icon, "appointment-soon");
        assert_eq!(pausa.summary, "Hora de una pausa");
        assert!(pausa.body.contains("pantalla"));

        let agua = hydration_notification();
        assert_eq!(agua.icon, "weather-showers");
        assert_eq!(agua.summary, "Hora de tomar agua");
        assert!(agua.body.contains("agua"));

        // Son avisos distintos: no se confunde uno con el otro.
        assert_ne!(pausa.summary, agua.summary);
    }

    #[test]
    fn sin_configuracion_los_recordatorios_quedan_apagados() {
        for content in ["{}", "no es json", r#"{"break_reminders":{}}"#] {
            assert!(!break_reminders_from_json(content).enabled, "{content}");
        }
    }

    #[test]
    fn prendidos_sólo_si_la_clave_dice_true() {
        let on = break_reminders_from_json(r#"{"break_reminders":{"enabled":true}}"#);
        assert!(on.enabled);
        let off = break_reminders_from_json(r#"{"break_reminders":{"enabled":false}}"#);
        assert!(!off.enabled);
        let texto = break_reminders_from_json(r#"{"break_reminders":{"enabled":"true"}}"#);
        assert!(!texto.enabled);
    }

    #[test]
    fn el_intervalo_sale_de_los_minutos_o_del_valor_por_omisión() {
        assert_eq!(break_reminders_from_json("{}").every, 50 * MIN);
        let con = |m: &str| {
            break_reminders_from_json(&format!(r#"{{"break_reminders":{{"every_minutes":{m}}}}}"#))
                .every
        };
        assert_eq!(con("30"), 30 * MIN);
        assert_eq!(con(r#""mucho""#), 50 * MIN);
        assert_eq!(con("0"), Duration::ZERO);
    }

    #[test]
    fn no_avisa_antes_del_intervalo_y_avisa_justo_al_alcanzarlo() {
        let mut r = BreakReminder::default();
        let every = 10 * MIN;
        assert!(!r.add_active(4 * MIN, every));
        assert!(!r.add_active(5 * MIN, every));
        assert!(r.add_active(MIN, every));
    }

    #[test]
    fn tras_avisar_la_cuenta_vuelve_a_cero() {
        let mut r = BreakReminder::default();
        let every = 10 * MIN;
        assert!(r.add_active(every, every));
        assert!(!r.add_active(9 * MIN, every));
        assert!(r.add_active(MIN, every));
    }

    #[test]
    fn con_intervalo_cero_nunca_avisa() {
        let mut r = BreakReminder::default();
        for _ in 0..5 {
            assert!(!r.add_active(100 * MIN, Duration::ZERO));
        }
        // Y no arrastra nada al prenderlo después.
        assert!(!r.add_active(MIN, 10 * MIN));
    }

    #[test]
    fn reiniciar_borra_lo_acumulado() {
        let mut r = BreakReminder::default();
        let every = 10 * MIN;
        assert!(!r.add_active(9 * MIN, every));
        r.reset();
        assert!(!r.add_active(2 * MIN, every));
    }

    fn config(enabled: bool, every: Duration) -> BreakReminders {
        BreakReminders { enabled, every }
    }

    #[test]
    fn apagado_nunca_avisa_y_reinicia_la_cuenta() {
        let mut r = BreakReminder::default();
        let on = config(true, 2 * MIN);
        assert!(!r.due(&on, true, MIN));
        assert!(!r.due(&config(false, 2 * MIN), true, 10 * MIN));
        // Al volver a prenderlo la cuenta empezó de cero: tarda las dos vueltas.
        assert!(!r.due(&on, true, MIN));
        assert!(r.due(&on, true, MIN));
    }

    #[test]
    fn prendido_y_activo_avisa_al_alcanzar_el_intervalo_y_reinicia() {
        let mut r = BreakReminder::default();
        let on = config(true, 2 * MIN);
        assert!(!r.due(&on, true, MIN));
        assert!(r.due(&on, true, MIN));
        assert!(!r.due(&on, true, MIN));
    }

    #[test]
    fn prendido_pero_inactivo_no_avisa_ni_acumula() {
        let mut r = BreakReminder::default();
        let on = config(true, 2 * MIN);
        for _ in 0..10 {
            assert!(!r.due(&on, false, MIN));
        }
        assert!(!r.due(&on, true, MIN));
        assert!(r.due(&on, true, MIN));
    }

    #[test]
    fn la_configuracion_se_lee_de_la_ruta_de_vasak_conf() {
        use crate::store::tests::TempDir;
        // `VASAK_CONFIG_PATH` es del proceso: serializamos con las otras pruebas
        // que la pisan (ver `config::CONFIG_ENV_LOCK`).
        let _env = crate::config::CONFIG_ENV_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let temp = TempDir::new("recordatorios");
        let file = temp.0.join("vasak.conf");
        std::fs::write(
            &file,
            r#"{"break_reminders":{"enabled":true,"every_minutes":20},
                "hydration_reminders":{"enabled":true,"every_minutes":45},
                "reminders_window":{"from_hour":22,"to_hour":6}}"#,
        )
        .expect("se escribe la configuración");

        // Una sola prueba toca la variable de entorno (las pruebas corren en
        // paralelo), así que todas las lecturas de archivo van juntas acá.
        std::env::set_var("VASAK_CONFIG_PATH", &file);
        let leida = read_break_reminders();
        let hidratacion = read_hydration_reminders();
        let franja = read_reminder_window();
        std::env::set_var("VASAK_CONFIG_PATH", temp.0.join("no-existe.conf"));
        let ausente = read_break_reminders();
        let hidratacion_ausente = read_hydration_reminders();
        let franja_ausente = read_reminder_window();
        std::env::remove_var("VASAK_CONFIG_PATH");

        assert!(leida.enabled);
        assert_eq!(leida.every, Duration::from_secs(1200));
        assert!(hidratacion.enabled);
        assert_eq!(hidratacion.every, 45 * MIN);
        assert_eq!(
            franja,
            Window {
                from_hour: 22,
                to_hour: 6
            }
        );
        assert!(!ausente.enabled);
        assert!(!hidratacion_ausente.enabled);
        assert_eq!(hidratacion_ausente.every, 30 * MIN);
        assert_eq!(franja_ausente, Window::default());
    }

    #[test]
    fn la_hidratacion_queda_apagada_sin_seccion_o_con_enabled_inválido() {
        for content in [
            "{}",
            "no es json",
            r#"{"hydration_reminders":{}}"#,
            r#"{"hydration_reminders":{"enabled":"true"}}"#,
            r#"{"break_reminders":{"enabled":true}}"#,
        ] {
            assert!(!hydration_reminders_from_json(content).enabled, "{content}");
        }
        let on = hydration_reminders_from_json(r#"{"hydration_reminders":{"enabled":true}}"#);
        assert!(on.enabled);
    }

    #[test]
    fn el_intervalo_de_hidratacion_es_30_minutos_por_omisión() {
        assert_eq!(hydration_reminders_from_json("{}").every, 30 * MIN);
        let con = |m: &str| {
            hydration_reminders_from_json(&format!(
                r#"{{"hydration_reminders":{{"every_minutes":{m}}}}}"#
            ))
            .every
        };
        assert_eq!(con("45"), 45 * MIN);
        assert_eq!(con(r#""mucho""#), 30 * MIN);
        assert_eq!(con("0"), Duration::ZERO);
    }

    /// Los dos recordatorios nuevos tienen la misma forma: se prueban juntos.
    type Nuevo = (&'static str, fn(&str) -> ReminderConfig, u64);
    const NUEVOS: [Nuevo; 2] = [
        ("eye_rest_reminders", eye_rest_reminders_from_json, 20),
        ("posture_reminders", posture_reminders_from_json, 30),
    ];

    #[test]
    fn el_descanso_visual_y_la_postura_quedan_apagados_sin_seccion_o_con_enabled_inválido() {
        for (section, parse, _) in NUEVOS {
            for content in [
                "{}".to_string(),
                "no es json".to_string(),
                format!(r#"{{"{section}":{{}}}}"#),
                format!(r#"{{"{section}":{{"enabled":"true"}}}}"#),
                // La sección de otro recordatorio no los prende.
                r#"{"break_reminders":{"enabled":true},"hydration_reminders":{"enabled":true}}"#
                    .to_string(),
            ] {
                assert!(!parse(&content).enabled, "{section}: {content}");
            }
            let on = parse(&format!(r#"{{"{section}":{{"enabled":true}}}}"#));
            assert!(on.enabled, "{section}");
        }
    }

    #[test]
    fn el_intervalo_por_omisión_es_20_min_de_vista_y_30_de_postura() {
        for (section, parse, default) in NUEVOS {
            assert_eq!(
                parse("{}").every,
                Duration::from_secs(default * 60),
                "{section}"
            );
            let con = |m: &str| parse(&format!(r#"{{"{section}":{{"every_minutes":{m}}}}}"#)).every;
            assert_eq!(con("45"), 45 * MIN, "{section}");
            assert_eq!(
                con(r#""mucho""#),
                Duration::from_secs(default * 60),
                "{section}"
            );
            assert_eq!(con("0"), Duration::ZERO, "{section}");
        }
    }

    #[test]
    fn el_descanso_visual_y_la_postura_avisan_al_intervalo_con_la_persona_activa() {
        for (section, parse, default) in NUEVOS {
            let on = parse(&format!(r#"{{"{section}":{{"enabled":true}}}}"#));
            let mut r = BreakReminder::default();
            for _ in 1..default {
                assert!(!r.due(&on, true, MIN), "{section}: avisó antes de tiempo");
            }
            assert!(r.due(&on, true, MIN), "{section}: no avisó al intervalo");
            assert!(!r.due(&on, true, MIN), "{section}: no reinició la cuenta");
        }
    }

    #[test]
    fn el_descanso_visual_y_la_postura_no_avisan_ni_acumulan_con_la_persona_inactiva() {
        for (section, parse, default) in NUEVOS {
            let on = parse(&format!(r#"{{"{section}":{{"enabled":true}}}}"#));
            let mut r = BreakReminder::default();
            for _ in 0..(default * 3) {
                assert!(!r.due(&on, false, MIN), "{section}");
            }
            // Lo inactivo no sumó: sigue faltando el intervalo entero.
            for _ in 1..default {
                assert!(!r.due(&on, true, MIN), "{section}");
            }
            assert!(r.due(&on, true, MIN), "{section}");
        }
    }

    #[test]
    fn el_descanso_visual_y_la_postura_apagados_no_avisan_nunca() {
        for (section, parse, default) in NUEVOS {
            let off = parse(&format!(r#"{{"{section}":{{"enabled":false}}}}"#));
            let mut r = BreakReminder::default();
            for _ in 0..(default * 3) {
                assert!(!r.due(&off, true, MIN), "{section}");
            }
        }
    }

    #[test]
    fn el_aviso_de_descanso_visual_y_el_de_postura_tienen_su_texto_y_su_icono() {
        let vista = eye_rest_notification();
        assert_eq!(vista.icon, "eye");
        assert_eq!(vista.summary, "Descansá la vista");
        let postura = posture_notification();
        assert_eq!(postura.icon, "user-info");
        assert_eq!(postura.summary, "Corregí la postura");
        // Cuatro avisos distintos: ninguno se confunde con otro.
        let summaries = [
            break_notification().summary,
            hydration_notification().summary,
            vista.summary,
            postura.summary,
        ];
        for (i, a) in summaries.iter().enumerate() {
            for b in &summaries[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn el_descanso_visual_y_la_postura_se_leen_de_la_ruta_de_vasak_conf() {
        use crate::store::tests::TempDir;
        let _env = crate::config::CONFIG_ENV_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let temp = TempDir::new("recordatorios-nuevos");
        let file = temp.0.join("vasak.conf");
        std::fs::write(
            &file,
            r#"{"eye_rest_reminders":{"enabled":true,"every_minutes":25},
                "posture_reminders":{"enabled":true,"every_minutes":40}}"#,
        )
        .expect("se escribe la configuración");

        std::env::set_var("VASAK_CONFIG_PATH", &file);
        let vista = read_eye_rest_reminders();
        let postura = read_posture_reminders();
        std::env::set_var("VASAK_CONFIG_PATH", temp.0.join("no-existe.conf"));
        let vista_ausente = read_eye_rest_reminders();
        let postura_ausente = read_posture_reminders();
        std::env::remove_var("VASAK_CONFIG_PATH");

        assert!(vista.enabled);
        assert_eq!(vista.every, 25 * MIN);
        assert!(postura.enabled);
        assert_eq!(postura.every, 40 * MIN);
        assert!(!vista_ausente.enabled);
        assert_eq!(vista_ausente.every, 20 * MIN);
        assert!(!postura_ausente.enabled);
        assert_eq!(postura_ausente.every, 30 * MIN);
    }

    fn franja(from_hour: u32, to_hour: u32) -> Window {
        Window { from_hour, to_hour }
    }

    #[test]
    fn sin_seccion_la_franja_es_todo_el_dia() {
        for content in ["{}", "no es json", r#"{"reminders_window":{}}"#] {
            assert_eq!(window_from_json(content), franja(0, 24), "{content}");
        }
    }

    #[test]
    fn la_franja_lee_las_horas_y_las_acota_a_0_24() {
        let leer = |s: &str| window_from_json(&format!(r#"{{"reminders_window":{s}}}"#));
        assert_eq!(leer(r#"{"from_hour":9,"to_hour":18}"#), franja(9, 18));
        assert_eq!(leer(r#"{"from_hour":9}"#), franja(9, 24));
        assert_eq!(leer(r#"{"to_hour":18}"#), franja(0, 18));
        assert_eq!(leer(r#"{"from_hour":30,"to_hour":99}"#), franja(24, 24));
        // Un valor que no es entero no negativo cae en el valor por omisión.
        assert_eq!(leer(r#"{"from_hour":-3,"to_hour":"tarde"}"#), franja(0, 24));
    }

    #[test]
    fn una_franja_normal_avisa_dentro_y_no_fuera_con_el_final_exclusivo() {
        let w = franja(9, 18);
        for h in [9, 12, 17] {
            assert!(within_window(h, &w), "{h} está dentro");
        }
        // 18 es el final: exclusivo.
        for h in [0, 8, 18, 23] {
            assert!(!within_window(h, &w), "{h} está fuera");
        }
    }

    #[test]
    fn con_los_extremos_iguales_no_hay_restricción() {
        let w = franja(9, 9);
        for h in 0..24 {
            assert!(within_window(h, &w), "{h}");
        }
    }

    #[test]
    fn una_franja_que_cruza_medianoche_cubre_la_noche_y_la_madrugada() {
        let w = franja(22, 6);
        for h in [22, 23, 0, 5] {
            assert!(within_window(h, &w), "{h} está dentro");
        }
        // 6 es el final: exclusivo; 21 es justo antes del comienzo.
        for h in [6, 12, 21] {
            assert!(!within_window(h, &w), "{h} está fuera");
        }
    }

    #[test]
    fn la_franja_de_todo_el_dia_siempre_avisa() {
        for h in 0..24 {
            assert!(within_window(h, &franja(0, 24)), "{h}");
            assert!(within_window(h, &Window::default()), "{h}");
        }
    }

    #[test]
    fn la_inhibicion_calla_el_aviso_aunque_toque_y_este_en_franja() {
        // La prueba clave de vasak-health-service#4: llegó al intervalo y cae en
        // la franja, pero no molestar / pantalla completa / juego lo apaga.
        assert!(should_fire(true, true, false));
        assert!(!should_fire(true, true, true));
    }

    #[test]
    fn fuera_de_la_franja_el_aviso_no_se_muestra() {
        assert!(!should_fire(true, false, false));
        assert!(!should_fire(true, false, true));
    }

    #[test]
    fn sin_llegar_al_intervalo_nunca_se_muestra_nada() {
        for in_window in [false, true] {
            for inhibited in [false, true] {
                assert!(!should_fire(false, in_window, inhibited));
            }
        }
    }

    fn cfg(minutes: u32) -> ReminderConfig {
        ReminderConfig {
            enabled: true,
            every: minutes * MIN,
        }
    }

    /// Los cuatro prendidos con intervalos distintos: 10, 20, 30 y 40 minutos.
    fn four_configs() -> Configs {
        Configs {
            break_: cfg(10),
            hydration: cfg(20),
            eye_rest: cfg(30),
            posture: cfg(40),
        }
    }

    #[test]
    fn cada_tipo_avisa_al_alcanzar_su_intervalo_y_reinicia() {
        let configs = four_configs();
        let mut reminders = Reminders::default();
        let mut seen = Vec::new();
        for _ in 0..8 {
            seen.push(reminders.tick(&configs, true, true, false, 10 * MIN));
        }
        let at = |n: usize| seen[n - 1];
        // Un paso de 10 min: avisa la pausa a los 10, la hidratación a los 20...
        assert_eq!(
            at(1),
            Fired {
                break_: true,
                ..Fired::default()
            }
        );
        assert_eq!(
            at(2),
            Fired {
                break_: true,
                hydration: true,
                ..Fired::default()
            }
        );
        assert_eq!(
            at(3),
            Fired {
                break_: true,
                eye_rest: true,
                ..Fired::default()
            }
        );
        // ...y a los 40 min avisan pausa, hidratación y postura a la vez, cada
        // una reiniciada por su cuenta (el descanso visual no se reinició).
        assert_eq!(
            at(4),
            Fired {
                break_: true,
                hydration: true,
                eye_rest: false,
                posture: true
            }
        );
        // Reinició: a los 50 min sólo vuelve a tocar la pausa.
        assert_eq!(
            at(5),
            Fired {
                break_: true,
                ..Fired::default()
            }
        );
    }

    #[test]
    fn inhibido_no_avisa_ninguno_aunque_toque_y_este_en_franja() {
        let configs = four_configs();
        let mut reminders = Reminders::default();
        // 40 min de una: alcanza el intervalo de los cuatro.
        let fired = reminders.tick(&configs, true, true, true, 40 * MIN);
        assert_eq!(fired, Fired::default());
        // Se descartó, no se encoló: al salir de la inhibición no hay ráfaga.
        let fired = reminders.tick(&configs, true, true, false, MIN);
        assert_eq!(fired, Fired::default());
    }

    #[test]
    fn fuera_de_la_franja_no_avisa_ninguno() {
        let configs = four_configs();
        let mut reminders = Reminders::default();
        let fired = reminders.tick(&configs, true, false, false, 40 * MIN);
        assert_eq!(fired, Fired::default());
    }

    #[test]
    fn inactivo_no_acumula_ni_avisa() {
        let configs = four_configs();
        let mut reminders = Reminders::default();
        assert_eq!(
            reminders.tick(&configs, false, true, false, 40 * MIN),
            Fired::default()
        );
        // Lo inactivo no se sumó: con un minuto activo todavía no toca nada.
        assert_eq!(
            reminders.tick(&configs, true, true, false, MIN),
            Fired::default()
        );
    }

    #[test]
    fn un_tipo_apagado_no_avisa_y_los_demas_siguen() {
        let mut configs = four_configs();
        configs.hydration.enabled = false;
        let mut reminders = Reminders::default();
        let fired = reminders.tick(&configs, true, true, false, 40 * MIN);
        assert_eq!(
            fired,
            Fired {
                break_: true,
                hydration: false,
                eye_rest: true,
                posture: true
            }
        );
    }

    #[test]
    fn las_cuatro_secciones_se_releen_de_vasak_conf() {
        use crate::store::tests::TempDir;
        let _env = crate::config::CONFIG_ENV_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let temp = TempDir::new("configs-cuatro");
        let file = temp.0.join("vasak.conf");
        std::fs::write(
            &file,
            r#"{"break_reminders":{"enabled":true,"every_minutes":11},
                "hydration_reminders":{"enabled":true,"every_minutes":22},
                "eye_rest_reminders":{"enabled":true,"every_minutes":33},
                "posture_reminders":{"enabled":true,"every_minutes":44}}"#,
        )
        .expect("se escribe la configuración");

        std::env::set_var("VASAK_CONFIG_PATH", &file);
        let leidas = Configs::read();
        std::env::set_var("VASAK_CONFIG_PATH", temp.0.join("no-existe.conf"));
        let ausentes = Configs::read();
        std::env::remove_var("VASAK_CONFIG_PATH");

        for (config, minutes) in [
            (&leidas.break_, 11),
            (&leidas.hydration, 22),
            (&leidas.eye_rest, 33),
            (&leidas.posture, 44),
        ] {
            assert!(config.enabled);
            assert_eq!(config.every, minutes * MIN);
        }
        for config in [
            &ausentes.break_,
            &ausentes.hydration,
            &ausentes.eye_rest,
            &ausentes.posture,
        ] {
            assert!(!config.enabled);
        }
        assert_eq!(ausentes.break_.every, 50 * MIN);
        assert_eq!(ausentes.hydration.every, 30 * MIN);
        assert_eq!(ausentes.eye_rest.every, 20 * MIN);
        assert_eq!(ausentes.posture.every, 30 * MIN);
    }
}
