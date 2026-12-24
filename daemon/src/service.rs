//! La interfaz D-Bus: lo que el escritorio y Configuración pueden pedirle.
//!
//! Los nombres de los métodos en el bus son los mismos de Rust en PascalCase
//! (`push_sample` → `PushSample`), y están declarados una sola vez, igual, en el
//! proxy del crate `vasak-health-protocol`.

use zbus::fdo::Error as FdoError;
use zbus::interface;

use std::sync::Arc;

use vasak_health_protocol::ScreenTimeReport;

use crate::recorder::{parse_range, Recorder};

pub struct HealthService {
    pub recorder: Arc<Recorder>,
}

#[interface(name = "ar.net.vasak.os.Health")]
impl HealthService {
    // ── Ingreso: lo empuja el escritorio ──────────────────────────────────────

    /// Una muestra: la aplicación enfocada (vacío si ninguna) y el bloqueo.
    fn push_sample(&self, app_id: &str, locked: bool) {
        let app = Some(app_id).filter(|app| !app.trim().is_empty());
        self.recorder.on_sample(app, locked);
    }

    /// Empezó la inactividad hace `idle_ms` milisegundos.
    fn idle_started(&self, idle_ms: u64) {
        self.recorder.on_idle_started(idle_ms);
    }

    /// Volvió la actividad.
    fn idle_ended(&self) {
        self.recorder.on_idle_ended();
    }

    /// Se perdió la detección de inactividad.
    fn idle_monitor_lost(&self) {
        self.recorder.on_idle_monitor_lost();
    }

    /// Prende o apaga la inhibición de los recordatorios (no molestar, una
    /// aplicación a pantalla completa o el modo juego). Lo empuja el escritorio,
    /// que combina los tres estados en uno: con inhibición no se muestra ningún
    /// aviso de pausa, hidratación, descanso visual ni postura, aunque el tiempo
    /// se siga contando (vasak-health-service#4).
    fn set_inhibited(&self, inhibited: bool) {
        self.recorder.set_inhibited(inhibited);
    }

    /// Guarda todo lo contado: antes de cerrar la sesión o apagar.
    fn flush(&self) {
        self.recorder.save_everything();
    }

    // ── Consulta y control: el escritorio y Configuración ─────────────────────

    /// Los días de `from` a `to` (`AAAA-MM-DD`, los dos incluidos).
    fn screen_time(&self, from: &str, to: &str) -> Result<ScreenTimeReport, FdoError> {
        let (from, to) = parse_range(from, to).map_err(FdoError::InvalidArgs)?;
        Ok(self.recorder.report(from, to))
    }

    /// Exporta los días de `from` a `to` a `format` (`csv` o `json`) y devuelve
    /// el contenido. Respeta el mismo tope de rango que `screen_time`; quien
    /// llama elige dónde guardarlo.
    fn export_screen_time(&self, from: &str, to: &str, format: &str) -> Result<String, FdoError> {
        let (from, to) = parse_range(from, to).map_err(FdoError::InvalidArgs)?;
        let report = self.recorder.report(from, to);
        match format {
            "csv" => Ok(crate::export::to_csv(&report)),
            "json" => {
                crate::export::to_json(&report).map_err(|err| FdoError::Failed(err.to_string()))
            }
            other => Err(FdoError::InvalidArgs(format!(
                "formato desconocido: {other}"
            ))),
        }
    }

    /// Borra todo el historial.
    fn clear_screen_time(&self) -> Result<(), FdoError> {
        self.recorder.clear().map_err(FdoError::Failed)
    }

    /// Prende o apaga el registro en el acto.
    fn set_enabled(&self, enabled: bool) {
        self.recorder.set_enabled(enabled);
    }

    /// Si el registro está prendido.
    fn enabled(&self) -> bool {
        self.recorder.is_enabled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service() -> HealthService {
        HealthService {
            recorder: Arc::new(Recorder::new(None, true)),
        }
    }

    #[test]
    fn exportar_en_csv_devuelve_el_encabezado() {
        let csv = service()
            .export_screen_time("2026-03-16", "2026-03-17", "csv")
            .unwrap();
        assert!(csv.starts_with("fecha,app_id,categoria,milisegundos\n"));
    }

    #[test]
    fn exportar_en_json_devuelve_un_informe_valido() {
        let json = service()
            .export_screen_time("2026-03-16", "2026-03-17", "json")
            .unwrap();
        assert!(serde_json::from_str::<ScreenTimeReport>(&json).is_ok());
    }

    #[test]
    fn exportar_con_un_formato_desconocido_da_argumentos_invalidos() {
        let err = service()
            .export_screen_time("2026-03-16", "2026-03-17", "xml")
            .unwrap_err();
        assert!(matches!(err, FdoError::InvalidArgs(_)));
    }

    #[test]
    fn exportar_un_rango_pasado_del_tope_da_argumentos_invalidos() {
        let err = service()
            .export_screen_time("2026-01-01", "2026-12-31", "csv")
            .unwrap_err();
        assert!(matches!(err, FdoError::InvalidArgs(_)));
    }

    #[test]
    fn set_inhibited_prende_y_apaga_la_inhibicion_del_registro() {
        let service = service();
        assert!(!service.recorder.is_inhibited());
        service.set_inhibited(true);
        assert!(service.recorder.is_inhibited());
        service.set_inhibited(false);
        assert!(!service.recorder.is_inhibited());
    }
}
