//! Exportar un informe de tiempo de pantalla a CSV o JSON para que la persona
//! se lo lleve.
//!
//! El rango y su tope (62 días) los decide quien consulta, con `parse_range`;
//! acá sólo se le da forma a lo ya consultado. Se devuelve el contenido como
//! texto: quién lo guarda y dónde lo decide Configuración, con su propio
//! diálogo de archivo.

use vasak_health_protocol::ScreenTimeReport;

/// Una fila por aplicación y día, con el total de ese día en milisegundos. El
/// desglose por hora queda sólo en el JSON: el CSV es el resumen que se abre en
/// una planilla.
pub fn to_csv(report: &ScreenTimeReport) -> String {
    let mut out = String::from("fecha,app_id,categoria,milisegundos\n");
    for day in &report.days {
        for app in &day.apps {
            out.push_str(&csv_field(&day.date));
            out.push(',');
            out.push_str(&csv_field(&app.app_id));
            out.push(',');
            out.push_str(&csv_field(&app.category));
            out.push(',');
            out.push_str(&app.millis.to_string());
            out.push('\n');
        }
    }
    out
}

/// El informe entero, con el desglose por hora. serde ya lo serializa.
pub fn to_json(report: &ScreenTimeReport) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(report)
}

/// Escapa un campo CSV (RFC 4180) y neutraliza la inyección de fórmulas.
///
/// Un `app_id` o una categoría pueden traer una coma, una comilla o un salto de
/// línea, y sin escaparlos la fila se corre de columna: si trae alguno, se
/// encierra en comillas y se duplican las comillas de adentro.
///
/// Y una planilla **evalúa** como fórmula un campo que empieza con `=`, `+`, `-`,
/// `@`, tabulador o retorno de carro —aunque esté entre comillas—. El `app_id` lo
/// controla la aplicación enfocada, así que un valor como `=1+1` se volvería una
/// fórmula al abrir el CSV. Se le antepone un apóstrofo para que la planilla lo
/// trate como texto (CWE-1236, lista de prefijos de OWASP).
fn csv_field(value: &str) -> String {
    let value = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vasak_health_protocol::{AppUsage, DayUsage};

    fn app(app_id: &str, category: &str, millis: u64) -> AppUsage {
        let mut hours = vec![0; 24];
        hours[9] = millis;
        AppUsage {
            app_id: app_id.into(),
            category: category.into(),
            millis,
            hours,
        }
    }

    fn report(days: Vec<DayUsage>) -> ScreenTimeReport {
        ScreenTimeReport {
            enabled: true,
            today: "2026-03-17".into(),
            first_day: "2026-03-16".into(),
            days,
        }
    }

    fn two_days() -> ScreenTimeReport {
        report(vec![
            DayUsage {
                date: "2026-03-16".into(),
                apps: vec![
                    app("firefox", "Network", 3_600_000),
                    app("code", "Development", 1_500),
                ],
            },
            DayUsage {
                date: "2026-03-17".into(),
                apps: vec![app("steam", "Game", 42)],
            },
        ])
    }

    #[test]
    fn el_csv_refleja_los_totales_del_informe_en_orden() {
        let expected = "fecha,app_id,categoria,milisegundos\n\
            2026-03-16,firefox,Network,3600000\n\
            2026-03-16,code,Development,1500\n\
            2026-03-17,steam,Game,42\n";
        assert_eq!(to_csv(&two_days()), expected);
    }

    #[test]
    fn el_csv_de_un_informe_vacio_lleva_solo_el_encabezado() {
        assert_eq!(
            to_csv(&report(vec![])),
            "fecha,app_id,categoria,milisegundos\n"
        );
    }

    #[test]
    fn el_csv_formatea_un_total_enorme_sin_notacion_cientifica() {
        let big = report(vec![DayUsage {
            date: "2026-03-16".into(),
            apps: vec![app("a", "", u64::MAX)],
        }]);
        assert!(to_csv(&big).ends_with("2026-03-16,a,,18446744073709551615\n"));
    }

    #[test]
    fn el_csv_escapa_comas_y_comillas_sin_correr_las_columnas() {
        let tricky = report(vec![DayUsage {
            date: "2026-03-16".into(),
            apps: vec![app("a,\"b", "Juegos, \"demos\"", 7)],
        }]);
        let csv = to_csv(&tricky);
        let row = csv.lines().nth(1).unwrap();
        assert_eq!(row, "2026-03-16,\"a,\"\"b\",\"Juegos, \"\"demos\"\"\",7");
    }

    #[test]
    fn el_csv_encierra_en_comillas_un_campo_con_salto_de_linea() {
        let multi = report(vec![DayUsage {
            date: "2026-03-16".into(),
            apps: vec![app("a\nb", "", 1)],
        }]);
        assert!(to_csv(&multi).contains("2026-03-16,\"a\nb\",,1\n"));
    }

    #[test]
    fn el_csv_neutraliza_un_campo_que_una_planilla_evaluaria_como_formula() {
        let row_of = |app_id: &str, category: &str| {
            let r = report(vec![DayUsage {
                date: "2026-03-16".into(),
                apps: vec![app(app_id, category, 5)],
            }]);
            to_csv(&r).lines().nth(1).unwrap().to_string()
        };
        assert_eq!(row_of("=1+1", ""), "2026-03-16,'=1+1,,5");
        assert_eq!(row_of("+1", ""), "2026-03-16,'+1,,5");
        assert_eq!(row_of("x", "-cmd"), "2026-03-16,x,'-cmd,5");
        assert_eq!(row_of("@SUM(A1)", ""), "2026-03-16,'@SUM(A1),,5");
        // el apóstrofo va primero y después el entrecomillado RFC 4180
        assert_eq!(row_of("=a,b", ""), "2026-03-16,\"'=a,b\",,5");
        // tab y CR también disparan fórmulas; el CR además fuerza el entrecomillado
        assert_eq!(row_of("\t=1+1", ""), "2026-03-16,'\t=1+1,,5");
        assert_eq!(row_of("\r=1+1", ""), "2026-03-16,\"'\r=1+1\",,5");
        // un nombre normal no cambia
        assert_eq!(row_of("firefox", "Network"), "2026-03-16,firefox,Network,5");
    }

    #[test]
    fn el_json_vuelve_igual_al_informe_original() {
        let original = two_days();
        let json = to_json(&original).unwrap();
        let back: ScreenTimeReport = serde_json::from_str(&json).unwrap();
        assert_eq!(back, original);
    }
}
