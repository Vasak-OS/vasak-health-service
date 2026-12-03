//! Metas de tiempo por aplicación o categoría (vasak-health-service#13).
//!
//! Opt-in: sin la sección `goals` en `vasak.conf` no hace nada. Cada meta apunta
//! a una aplicación (`app`) o a una categoría freedesktop (`category`), y lleva o
//! un **tope** (`limit_minutes`, que conviene no pasar) o un **objetivo**
//! (`target_minutes`, que conviene alcanzar). Las dos formas disparan al cruzar su
//! umbral de tiempo *acumulado en el día*: la diferencia es sólo el aviso.
//!
//! Al disparar, el servicio manda una notificación y —si la gamificación está
//! prendida— emite un evento (`goal-met` o `limit-exceeded`) por el mismo canal
//! que los recordatorios. Cada meta avisa una sola vez por día; al cambiar el día
//! se rearma.
//!
//! La lógica de umbral ([`GoalTracker::due`]) y el cálculo del uso
//! ([`evaluate`]) son puros —toman la fecha y el informe por parámetro— para
//! poder probarlos sin reloj ni D-Bus, como en `reminders`. Settings escribe las
//! metas en `vasak.conf` y el servicio las relee por tick, así que no hace falta
//! un método de D-Bus nuevo.

use std::collections::HashSet;

use chrono::NaiveDate;

use vasak_health_protocol::ScreenTimeReport;

use crate::config;

const MILLIS_PER_MINUTE: u64 = 60_000;

/// A qué apunta una meta: una aplicación por su `app-id`, o una categoría
/// freedesktop (`Game`, `Development`…) como la que trae cada `AppUsage`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    App(String),
    Category(String),
}

/// La dirección de la meta: un tope que no conviene pasar, o un objetivo a
/// alcanzar. Las dos disparan al llegar al umbral; cambia el texto del aviso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Limit,
    Target,
}

/// Una meta leída de `vasak.conf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goal {
    pub target: Target,
    pub kind: Kind,
    pub minutes: u64,
}

impl Goal {
    /// Un id estable para recordar si la meta ya avisó hoy. No depende del orden
    /// en la config ni de los minutos: así subir o bajar el umbral no vuelve a
    /// disparar una meta ya cumplida en el mismo día.
    pub fn key(&self) -> String {
        let (scope, name) = match &self.target {
            Target::App(app) => ("app", app.as_str()),
            Target::Category(category) => ("cat", category.as_str()),
        };
        let dir = match self.kind {
            Kind::Limit => "limit",
            Kind::Target => "target",
        };
        format!("{scope}:{name}:{dir}")
    }
}

/// Lee la sección `goals` de `vasak.conf`: un arreglo de metas. Un elemento sin un
/// destino válido (`app` o `category` no vacíos) o sin un umbral válido
/// (`limit_minutes` o `target_minutes` entero positivo) se descarta en silencio.
/// Sin la sección, o con un archivo ilegible, no hay metas.
///
/// Dos metas con el mismo destino y dirección comparten [`Goal::key`], que es como
/// se las sigue y como se resuelve el aviso: una segunda con la misma clave
/// mostraría el umbral de la primera y silenciaría a una de las dos todo el día.
/// Por eso se queda la primera de cada clave y se descartan las demás.
pub fn goals_from_json(content: &str) -> Vec<Goal> {
    let Some(array) = serde_json::from_str::<serde_json::Value>(content)
        .ok()
        .and_then(|cfg| cfg.get("goals").cloned())
        .and_then(|goals| goals.as_array().cloned())
    else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    array
        .iter()
        .filter_map(parse_goal)
        .filter(|goal| seen.insert(goal.key()))
        .collect()
}

/// Una meta a partir de un elemento del arreglo. `app` gana sobre `category` y
/// `limit_minutes` sobre `target_minutes` si aparecieran los dos. Un umbral de
/// cero se descarta: una meta de cero minutos no tiene sentido.
fn parse_goal(value: &serde_json::Value) -> Option<Goal> {
    let text = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let target = if let Some(app) = text("app") {
        Target::App(app.to_string())
    } else {
        Target::Category(text("category")?.to_string())
    };
    let minutes = |key: &str| value.get(key).and_then(serde_json::Value::as_u64);
    let (kind, minutes) = if let Some(m) = minutes("limit_minutes") {
        (Kind::Limit, m)
    } else {
        (Kind::Target, minutes("target_minutes")?)
    };
    (minutes > 0).then_some(Goal {
        target,
        kind,
        minutes,
    })
}

/// Las metas de `vasak.conf`; vacío si el archivo no se puede leer.
pub fn read_goals() -> Vec<Goal> {
    config::config_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|content| goals_from_json(&content))
        .unwrap_or_default()
}

/// El uso acumulado de una meta y su umbral, en milisegundos. Separa el cálculo
/// —resolver la categoría, sumar las aplicaciones— de la decisión de disparar,
/// que es pura ([`GoalTracker::due`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalEval {
    pub key: String,
    pub used_millis: u64,
    pub threshold_millis: u64,
}

/// El uso de cada meta hoy, a partir del informe del día (`report(today, today)`).
/// Para una meta de aplicación, el uso de ese `app-id`; para una de categoría, la
/// suma de las aplicaciones de esa categoría. Puro: toma el informe por parámetro.
pub fn evaluate(goals: &[Goal], today: &ScreenTimeReport) -> Vec<GoalEval> {
    let apps = today
        .days
        .first()
        .map(|day| day.apps.as_slice())
        .unwrap_or_default();
    goals
        .iter()
        .map(|goal| {
            let used_millis = apps
                .iter()
                .filter(|usage| match &goal.target {
                    Target::App(app) => &usage.app_id == app,
                    Target::Category(category) => &usage.category == category,
                })
                .map(|usage| usage.millis)
                .sum();
            GoalEval {
                key: goal.key(),
                used_millis,
                threshold_millis: goal.minutes * MILLIS_PER_MINUTE,
            }
        })
        .collect()
}

/// Recuerda qué metas ya avisaron hoy; al cambiar el día se rearma.
#[derive(Default)]
pub struct GoalTracker {
    day: Option<NaiveDate>,
    fired: HashSet<String>,
}

impl GoalTracker {
    /// Las claves de las metas que cruzan su umbral en esta vuelta y todavía no
    /// avisaron hoy. Dispara exactamente al alcanzar el umbral
    /// (`used_millis >= threshold_millis`) y una sola vez por día: al cambiar
    /// `today` respecto de la última vuelta se olvida lo ya avisado. Un umbral en
    /// cero nunca dispara.
    pub fn due(&mut self, today: NaiveDate, evals: &[GoalEval]) -> Vec<String> {
        if self.day != Some(today) {
            self.day = Some(today);
            self.fired.clear();
        }
        let mut fired_now = Vec::new();
        for eval in evals {
            if eval.threshold_millis == 0 || self.fired.contains(&eval.key) {
                continue;
            }
            if eval.used_millis >= eval.threshold_millis {
                self.fired.insert(eval.key.clone());
                fired_now.push(eval.key.clone());
            }
        }
        fired_now
    }

    /// Marca como ya-avisadas las metas que hoy ya cruzaron su umbral, sin
    /// devolver ninguna. Es para el arranque del demonio: el acumulado del día ya
    /// está guardado, así que sin sembrar el estado un reinicio volvería a avisar
    /// (y a emitir el evento de gamificación) cada meta ya cumplida hoy. Una meta
    /// todavía por debajo del umbral queda sin marcar y avisa cuando lo cruce.
    pub fn prime(&mut self, today: NaiveDate, evals: &[GoalEval]) {
        self.due(today, evals);
    }
}

/// El nombre en español de una categoría freedesktop, para el texto del aviso.
/// Las que no están en la lista se muestran tal cual las escribió la persona.
fn category_label(category: &str) -> &str {
    match category {
        "AudioVideo" => "Multimedia",
        "Audio" => "Audio",
        "Video" => "Video",
        "Development" => "Desarrollo",
        "Education" => "Educación",
        "Game" => "Juegos",
        "Graphics" => "Gráficos",
        "Network" => "Red",
        "Office" => "Oficina",
        "Science" => "Ciencia",
        "Settings" => "Configuración",
        "System" => "Sistema",
        "Utility" => "Utilidades",
        other => other,
    }
}

/// El nombre a mostrar del destino de una meta: el `app-id` tal cual para una
/// aplicación, o la categoría en español.
fn target_label(target: &Target) -> &str {
    match target {
        Target::App(app) => app,
        Target::Category(category) => category_label(category),
    }
}

/// El aviso de una meta: ícono del tema, título y cuerpo. Devuelve cadenas
/// propias porque el texto depende de la meta. Puro, para fijarlo en una prueba
/// sin levantar un bus.
pub fn goal_notification(goal: &Goal) -> (String, String, String) {
    let label = target_label(&goal.target);
    let minutes = goal.minutes;
    match goal.kind {
        Kind::Limit => (
            "appointment-soon".to_string(),
            "Pasaste tu límite de tiempo".to_string(),
            format!("Llevás más de {minutes} min en {label} hoy."),
        ),
        Kind::Target => (
            "emblem-default".to_string(),
            "¡Meta cumplida!".to_string(),
            format!("Alcanzaste {minutes} min en {label} hoy."),
        ),
    }
}

/// El evento de gamificación de una meta: `goal-met` al alcanzar un objetivo,
/// `limit-exceeded` al pasar un tope.
pub fn event_kind(goal: &Goal) -> &'static str {
    match goal.kind {
        Kind::Limit => "limit-exceeded",
        Kind::Target => "goal-met",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vasak_health_protocol::{AppUsage, DayUsage};

    const MIN: u64 = MILLIS_PER_MINUTE;

    fn day(n: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, n).expect("fecha válida")
    }

    fn goal(target: Target, kind: Kind, minutes: u64) -> Goal {
        Goal {
            target,
            kind,
            minutes,
        }
    }

    fn app_goal(app: &str, kind: Kind, minutes: u64) -> Goal {
        goal(Target::App(app.to_string()), kind, minutes)
    }

    fn eval(key: &str, used_millis: u64, threshold_millis: u64) -> GoalEval {
        GoalEval {
            key: key.to_string(),
            used_millis,
            threshold_millis,
        }
    }

    fn usage(app_id: &str, category: &str, millis: u64) -> AppUsage {
        AppUsage {
            app_id: app_id.to_string(),
            category: category.to_string(),
            millis,
            hours: vec![0; 24],
        }
    }

    fn report(apps: Vec<AppUsage>) -> ScreenTimeReport {
        ScreenTimeReport {
            enabled: true,
            today: "2026-12-03".to_string(),
            first_day: "2026-12-03".to_string(),
            days: vec![DayUsage {
                date: "2026-12-03".to_string(),
                apps,
            }],
        }
    }

    // ── Umbral ───────────────────────────────────────────────────────────────

    #[test]
    fn la_meta_dispara_exactamente_en_el_umbral() {
        let mut t = GoalTracker::default();
        let umbral = 30 * MIN;
        assert!(t.due(day(3), &[eval("a", umbral - 1, umbral)]).is_empty());
        assert_eq!(t.due(day(3), &[eval("a", umbral, umbral)]), vec!["a"]);
    }

    #[test]
    fn la_meta_dispara_si_se_pasa_del_umbral_de_golpe() {
        let mut t = GoalTracker::default();
        assert_eq!(t.due(day(3), &[eval("a", 99 * MIN, 30 * MIN)]), vec!["a"]);
    }

    #[test]
    fn no_vuelve_a_disparar_la_misma_meta_el_mismo_dia() {
        let mut t = GoalTracker::default();
        assert_eq!(t.due(day(3), &[eval("a", 30 * MIN, 30 * MIN)]).len(), 1);
        assert!(t.due(day(3), &[eval("a", 30 * MIN, 30 * MIN)]).is_empty());
        assert!(t.due(day(3), &[eval("a", 90 * MIN, 30 * MIN)]).is_empty());
    }

    #[test]
    fn cada_meta_avisa_por_separado() {
        let mut t = GoalTracker::default();
        let umbral = 10 * MIN;
        assert_eq!(
            t.due(day(3), &[eval("a", umbral, umbral), eval("b", 0, umbral)]),
            vec!["a"]
        );
        assert_eq!(
            t.due(
                day(3),
                &[eval("a", umbral, umbral), eval("b", umbral, umbral)]
            ),
            vec!["b"]
        );
    }

    #[test]
    fn la_meta_se_rearma_al_cambiar_el_dia() {
        let mut t = GoalTracker::default();
        let e = [eval("a", 30 * MIN, 30 * MIN)];
        assert_eq!(t.due(day(3), &e).len(), 1);
        assert!(t.due(day(3), &e).is_empty());
        assert_eq!(t.due(day(4), &e), vec!["a"]);
        assert!(t.due(day(4), &e).is_empty());
    }

    #[test]
    fn un_umbral_en_cero_nunca_dispara() {
        let mut t = GoalTracker::default();
        assert!(t.due(day(3), &[eval("a", 0, 0)]).is_empty());
        assert!(t.due(day(3), &[eval("a", 5 * MIN, 0)]).is_empty());
    }

    // ── Cálculo del uso ──────────────────────────────────────────────────────

    #[test]
    fn la_categoria_suma_el_uso_de_varias_aplicaciones() {
        let r = report(vec![
            usage("steam", "Game", 10 * MIN),
            usage("lutris", "Game", 5 * MIN),
            usage("code", "Development", 99 * MIN),
        ]);
        let goals = [goal(Target::Category("Game".into()), Kind::Limit, 20)];
        let out = evaluate(&goals, &r);
        assert_eq!(out, vec![eval("cat:Game:limit", 15 * MIN, 20 * MIN)]);
    }

    #[test]
    fn la_meta_de_aplicacion_cuenta_solo_esa_aplicacion() {
        let r = report(vec![
            usage("steam", "Game", 10 * MIN),
            usage("lutris", "Game", 5 * MIN),
        ]);
        let out = evaluate(&[app_goal("steam", Kind::Limit, 60)], &r);
        assert_eq!(out[0].used_millis, 10 * MIN);
        assert_eq!(out[0].threshold_millis, 60 * MIN);
    }

    #[test]
    fn sin_el_dia_de_hoy_en_el_informe_el_uso_es_cero() {
        let mut r = report(vec![usage("steam", "Game", 10 * MIN)]);
        r.days.clear();
        let out = evaluate(&[app_goal("steam", Kind::Limit, 5)], &r);
        assert_eq!(out[0].used_millis, 0);
    }

    #[test]
    fn una_meta_sin_uso_evalua_cero() {
        let r = report(vec![usage("code", "Development", MIN)]);
        let out = evaluate(&[app_goal("steam", Kind::Target, 5)], &r);
        assert_eq!(out[0].used_millis, 0);
    }

    #[test]
    fn evaluar_y_disparar_juntos_respetan_el_umbral() {
        let goals = [app_goal("steam", Kind::Limit, 15)];
        let mut t = GoalTracker::default();
        let casi = report(vec![usage("steam", "Game", 15 * MIN - 1)]);
        let justo = report(vec![usage("steam", "Game", 15 * MIN)]);
        assert!(t.due(day(3), &evaluate(&goals, &casi)).is_empty());
        assert_eq!(
            t.due(day(3), &evaluate(&goals, &justo)),
            vec!["app:steam:limit"]
        );
    }

    // ── Lectura de la configuración ──────────────────────────────────────────

    #[test]
    fn se_leen_metas_de_aplicacion_y_categoria() {
        let g = goals_from_json(
            r#"{"goals":[
                {"app":"steam","limit_minutes":120},
                {"category":"Development","target_minutes":90}]}"#,
        );
        assert_eq!(
            g,
            vec![
                app_goal("steam", Kind::Limit, 120),
                goal(Target::Category("Development".into()), Kind::Target, 90),
            ]
        );
    }

    #[test]
    fn la_aplicacion_gana_sobre_la_categoria() {
        let g =
            goals_from_json(r#"{"goals":[{"app":"steam","category":"Game","limit_minutes":5}]}"#);
        assert_eq!(g, vec![app_goal("steam", Kind::Limit, 5)]);
    }

    #[test]
    fn el_tope_gana_sobre_el_objetivo() {
        let g = goals_from_json(r#"{"goals":[{"app":"a","limit_minutes":5,"target_minutes":9}]}"#);
        assert_eq!(g, vec![app_goal("a", Kind::Limit, 5)]);
    }

    #[test]
    fn se_descartan_las_metas_mal_formadas_y_se_conservan_las_buenas() {
        let g = goals_from_json(
            r#"{"goals":[
                {"limit_minutes":5},
                {"app":"","limit_minutes":5},
                {"app":"   ","limit_minutes":5},
                {"app":"a"},
                {"app":"b","limit_minutes":0},
                {"app":"c","target_minutes":0},
                {"app":"d","limit_minutes":-3},
                {"app":"e","limit_minutes":"10"},
                {"app":"f","limit_minutes":2.5},
                {"app":"ok","target_minutes":7}]}"#,
        );
        assert_eq!(g, vec![app_goal("ok", Kind::Target, 7)]);
    }

    #[test]
    fn sin_seccion_o_con_json_invalido_no_hay_metas() {
        assert!(goals_from_json("{}").is_empty());
        assert!(goals_from_json("no es json").is_empty());
        assert!(goals_from_json("").is_empty());
        assert!(goals_from_json(r#"{"goals":{"app":"a","limit_minutes":5}}"#).is_empty());
        assert!(goals_from_json(r#"{"goals":[]}"#).is_empty());
    }

    #[test]
    fn la_configuracion_de_metas_se_lee_de_la_ruta_de_vasak_conf() {
        use crate::store::tests::TempDir;
        let _env = crate::config::CONFIG_ENV_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let temp = TempDir::new("metas");
        let file = temp.0.join("vasak.conf");
        std::fs::write(&file, r#"{"goals":[{"app":"steam","limit_minutes":60}]}"#)
            .expect("se escribe la configuración");

        std::env::set_var("VASAK_CONFIG_PATH", &file);
        let leidas = read_goals();
        std::env::set_var("VASAK_CONFIG_PATH", temp.0.join("no-existe.conf"));
        let ausentes = read_goals();
        std::env::remove_var("VASAK_CONFIG_PATH");

        assert_eq!(leidas, vec![app_goal("steam", Kind::Limit, 60)]);
        assert!(ausentes.is_empty());
    }

    // ── Clave, aviso y evento ────────────────────────────────────────────────

    #[test]
    fn la_clave_es_estable_y_no_depende_de_los_minutos() {
        assert_eq!(app_goal("steam", Kind::Limit, 10).key(), "app:steam:limit");
        assert_eq!(app_goal("steam", Kind::Limit, 999).key(), "app:steam:limit");
        assert_eq!(
            goal(Target::Category("Development".into()), Kind::Target, 1).key(),
            "cat:Development:target"
        );
        assert_ne!(
            app_goal("x", Kind::Limit, 1).key(),
            app_goal("x", Kind::Target, 1).key()
        );
        assert_ne!(
            app_goal("Game", Kind::Limit, 1).key(),
            goal(Target::Category("Game".into()), Kind::Limit, 1).key()
        );
    }

    #[test]
    fn el_aviso_distingue_tope_de_objetivo() {
        let (_, titulo_tope, cuerpo_tope) = goal_notification(&app_goal("steam", Kind::Limit, 120));
        let (_, titulo_meta, cuerpo_meta) =
            goal_notification(&app_goal("steam", Kind::Target, 120));
        assert_eq!(titulo_tope, "Pasaste tu límite de tiempo");
        assert_eq!(titulo_meta, "¡Meta cumplida!");
        assert!(cuerpo_tope.contains("120") && cuerpo_tope.contains("steam"));
        assert!(cuerpo_meta.contains("120") && cuerpo_meta.contains("steam"));
    }

    #[test]
    fn el_aviso_muestra_la_categoria_en_espanol_y_la_aplicacion_cruda() {
        let (_, _, juegos) =
            goal_notification(&goal(Target::Category("Game".into()), Kind::Limit, 5));
        let (_, _, desarrollo) = goal_notification(&goal(
            Target::Category("Development".into()),
            Kind::Target,
            5,
        ));
        let (_, _, rara) =
            goal_notification(&goal(Target::Category("Otra".into()), Kind::Target, 5));
        let (_, _, app) = goal_notification(&app_goal("org.gnome.Game", Kind::Limit, 5));
        assert!(juegos.contains("Juegos") && !juegos.contains("Game"));
        assert!(desarrollo.contains("Desarrollo"));
        assert!(rara.contains("Otra"));
        assert!(app.contains("org.gnome.Game"));
    }

    #[test]
    fn el_evento_de_gamificacion_distingue_tope_de_objetivo() {
        assert_eq!(event_kind(&app_goal("a", Kind::Target, 1)), "goal-met");
        assert_eq!(event_kind(&app_goal("a", Kind::Limit, 1)), "limit-exceeded");
    }

    // ── Claves duplicadas y reinicio ─────────────────────────────────────────

    #[test]
    fn dos_metas_con_el_mismo_destino_y_direccion_dejan_solo_la_primera() {
        let json = r#"{"goals":[
            {"app":"steam","limit_minutes":120},
            {"app":"steam","limit_minutes":60}
        ]}"#;
        assert_eq!(
            goals_from_json(json),
            vec![app_goal("steam", Kind::Limit, 120)]
        );
    }

    #[test]
    fn el_mismo_destino_con_otra_direccion_no_se_descarta() {
        let json = r#"{"goals":[
            {"app":"steam","limit_minutes":120},
            {"app":"steam","target_minutes":30}
        ]}"#;
        assert_eq!(
            goals_from_json(json),
            vec![
                app_goal("steam", Kind::Limit, 120),
                app_goal("steam", Kind::Target, 30)
            ]
        );
    }

    #[test]
    fn tras_sembrar_un_reinicio_no_vuelve_a_avisar_la_meta_cumplida() {
        let mut t = GoalTracker::default();
        let e = [eval("a", 40 * MIN, 30 * MIN)];
        t.prime(day(3), &e);
        assert!(t.due(day(3), &e).is_empty());
    }

    #[test]
    fn sembrar_no_marca_la_meta_que_todavia_esta_bajo_el_umbral() {
        let mut t = GoalTracker::default();
        t.prime(day(3), &[eval("a", 10 * MIN, 30 * MIN)]);
        assert_eq!(t.due(day(3), &[eval("a", 30 * MIN, 30 * MIN)]), vec!["a"]);
    }

    #[test]
    fn sembrar_solo_marca_las_metas_ya_cumplidas() {
        let mut t = GoalTracker::default();
        let umbral = 30 * MIN;
        t.prime(
            day(3),
            &[eval("hecha", umbral, umbral), eval("falta", 0, umbral)],
        );
        let ahora = [eval("hecha", umbral, umbral), eval("falta", umbral, umbral)];
        assert_eq!(t.due(day(3), &ahora), vec!["falta"]);
    }

    #[test]
    fn la_meta_sembrada_se_rearma_al_cambiar_el_dia() {
        let mut t = GoalTracker::default();
        let e = [eval("a", 40 * MIN, 30 * MIN)];
        t.prime(day(3), &e);
        assert_eq!(t.due(day(4), &e), vec!["a"]);
    }
}
