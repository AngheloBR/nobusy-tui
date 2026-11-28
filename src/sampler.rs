//! Muestreo de CPU y RAM de un proceso: historial acotado para las gráficas.

use std::{collections::VecDeque, time::Instant};

use crate::proc::Usage;

/// Puntos máximos que se guardan de cada serie.
pub const HISTORY: usize = 60;

/// Historial de CPU (%, 0–100·núcleos) y RAM (bytes) de un PID.
#[derive(Debug)]
pub struct Sampler {
    pid: u32,
    hz: u64,
    last: Option<(Usage, Instant)>,
    cpu: VecDeque<f64>,
    ram: VecDeque<u64>,
}

impl Sampler {
    pub fn new(pid: u32, hz: u64) -> Self {
        Self {
            pid,
            hz,
            last: None,
            cpu: VecDeque::with_capacity(HISTORY),
            ram: VecDeque::with_capacity(HISTORY),
        }
    }

    /// Registra una muestra tomada en `now`.
    ///
    /// La CPU sale de la diferencia de ticks respecto a la muestra anterior. Si
    /// los ticks bajan, el PID se reutilizó y el punto es 0. Sin tiempo
    /// transcurrido no hay punto de CPU.
    pub fn push(&mut self, u: Usage, now: Instant) {
        if let Some((prev, t0)) = &self.last {
            let dt = now.saturating_duration_since(*t0).as_secs_f64();
            if dt > 0.0 {
                let pct = match u.cpu_ticks.checked_sub(prev.cpu_ticks) {
                    Some(dticks) => dticks as f64 / self.hz as f64 / dt * 100.0,
                    None => 0.0,
                };
                push_capped(&mut self.cpu, pct);
            }
        }
        push_capped(&mut self.ram, u.rss_bytes);
        self.last = Some((u, now));
    }

    pub fn cpu(&self) -> &VecDeque<f64> {
        &self.cpu
    }

    pub fn ram(&self) -> &VecDeque<u64> {
        &self.ram
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }
}

/// Añade `v` y descarta el punto más antiguo si se supera `HISTORY`.
fn push_capped<T>(serie: &mut VecDeque<T>, v: T) {
    if serie.len() == HISTORY {
        serie.pop_front();
    }
    serie.push_back(v);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn uso(cpu_ticks: u64, rss_bytes: u64) -> Usage {
        Usage {
            cpu_ticks,
            rss_bytes,
        }
    }

    #[test]
    fn primer_punto_no_da_cpu() {
        let t0 = Instant::now();
        let mut s = Sampler::new(42, 100);
        s.push(uso(100, 1024), t0);
        assert!(s.cpu().is_empty());
        assert_eq!(s.ram().len(), 1);
    }

    #[test]
    fn cpu_por_diferencia() {
        let t0 = Instant::now();
        let mut s = Sampler::new(42, 100);
        s.push(uso(100, 1024), t0);
        s.push(uso(150, 2048), t0 + Duration::from_secs(1));
        assert_eq!(s.cpu().back(), Some(&50.0));
        assert_eq!(s.ram().back(), Some(&2048));
    }

    #[test]
    fn historial_acotado() {
        let t0 = Instant::now();
        let mut s = Sampler::new(42, 100);
        for i in 0..70u64 {
            s.push(uso(i * 10, i), t0 + Duration::from_secs(i));
        }
        assert_eq!(s.cpu().len(), HISTORY);
        assert_eq!(s.ram().len(), HISTORY);
        assert_eq!(s.ram().front(), Some(&10));
        assert_eq!(s.ram().back(), Some(&69));
    }

    #[test]
    fn ticks_que_bajan_no_dan_negativo() {
        let t0 = Instant::now();
        let mut s = Sampler::new(42, 100);
        s.push(uso(500, 1024), t0);
        s.push(uso(20, 1024), t0 + Duration::from_secs(1));
        assert_eq!(s.cpu().back(), Some(&0.0));
    }

    #[test]
    fn mismo_instante_no_da_punto_de_cpu() {
        let t0 = Instant::now();
        let mut s = Sampler::new(42, 100);
        s.push(uso(100, 1024), t0);
        s.push(uso(150, 1024), t0);
        assert!(s.cpu().is_empty());
        assert_eq!(s.ram().len(), 2);
    }

    #[test]
    fn expone_pid() {
        let s = Sampler::new(4242, 100);
        assert_eq!(s.pid(), 4242);
    }
}
