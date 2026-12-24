//! How a run's end bounds its time, and what the energy it leaves behind
//! means for its spectra.

use crate::data::{
    field::Quantity,
    setting::{SettingSpec, Settings},
};

/// The automatic time limit of the energy-decay stop, in units of the
/// signal's duration plus the domain's transit time.
pub const AUTOMATIC_FACTOR: f64 = 100.0;

/// Energy left at the end, against its peak, above which the spectra are
/// of a truncated signal: sharp resonances broaden and ripple.
pub const TRUNCATION_DB: f64 = -40.0;

/// The least a plane wave's run measures its decay against, of the peak.
const PASSED_FLOOR: f64 = 1e-2;

/// Above this the spectra are unreliable near any resonance.
const UNRELIABLE_DB: f64 = -20.0;

/// The energy-decay stop's time limit, after its level and extrapolation.
pub fn time_limit_settings() -> Vec<SettingSpec> {
    vec![
        SettingSpec::choice(
            "time_limit",
            "Time limit",
            &[("automatic", "Automatic"), ("set", "Set")],
        )
        .when("stop", &["energy_decay"])
        .grouped("Stop")
        .described(
            "Ends a run whose energy has not decayed by then. Automatic is 100 times the \
             signal's duration plus the time light takes across the domain.",
        ),
        SettingSpec::number("max_time", "Maximum time", Quantity::Time, 100e-9)
            .min(0.0, false)
            .when("time_limit", &["set"])
            .grouped("Stop")
            .described(
                "The longest a run may take, for resonances too sharp for the automatic \
                 limit when extrapolation is off.",
            ),
    ]
}

/// The energy-decay stop's time limit if set, s; `None` for the automatic
/// one.
pub fn time_limit(settings: &Settings) -> Option<f64> {
    (settings.has("time_limit") && settings.choice("time_limit") == "set")
        .then(|| settings.number("max_time"))
}

/// The energy a run's decay is measured against: its peak, or, in a run
/// with a plane wave, what is left once the incident pulse has crossed the
/// domain. That pulse passes whatever the structure scatters, so its peak
/// says nothing of the scattered field, whose ringing a decay measured
/// against it cut short: a weak scatterer's at once. What scatters less
/// than `PASSED_FLOOR` of the peak is measured against that, so a run goes
/// at most 20 dB further below the peak than its level.
#[derive(Debug, Clone)]
pub struct Energy {
    signal_end: f64,
    passed: Option<f64>,
    peak: f64,
    reference: Option<f64>,
    last: f64,
}

impl Energy {
    /// For a run whose drives end at `signal_end`, s, and whose plane
    /// waves, if any, have crossed the domain by `passed`.
    pub fn new(signal_end: f64, passed: Option<f64>) -> Self {
        Self {
            signal_end,
            passed,
            peak: 0.0,
            reference: None,
            last: 0.0,
        }
    }

    /// Takes the energy in the domain at `time`, s.
    pub fn record(&mut self, time: f64, energy: f64) {
        self.peak = self.peak.max(energy);
        self.last = energy;
        if let Some(passed) = self.passed
            && time >= passed
            && self.reference.is_none()
        {
            self.reference = Some(energy);
        }
    }

    /// Whether any field has been seen yet.
    pub fn started(&self) -> bool {
        self.peak > 0.0
    }

    fn against(&self) -> f64 {
        self.reference.unwrap_or(self.peak)
    }

    /// The last energy against the reference, dB: against the peak until
    /// a plane wave has passed.
    pub fn db(&self) -> f64 {
        let against = self.against();
        if against > 0.0 {
            10.0 * (self.last / against).log10()
        } else if self.reference.is_some() {
            f64::NEG_INFINITY
        } else {
            f64::NAN
        }
    }

    /// Whether the energy at `time` has fallen to `level` (a ratio) of
    /// its reference, past the drives' end and any plane wave's passing.
    pub fn decayed(&self, time: f64, level: f64) -> bool {
        let end = self.passed.unwrap_or(self.signal_end);
        let against = match self.reference {
            Some(reference) => reference.max(PASSED_FLOOR * self.peak),
            None => self.peak,
        };
        time > end && (against == 0.0 || self.last <= level * against)
    }

    /// What the decay is measured against, for warnings.
    pub fn reference(&self) -> &'static str {
        if self.reference.is_some() {
            "its level once the plane wave had passed"
        } else {
            "its peak"
        }
    }
}

/// How a run ended without its energy decaying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The energy-decay stop's time limit, short of its level.
    TimeLimit,
    /// The duration stop.
    Duration,
}

/// The warning for a run that ended with `energy_db` left in the domain,
/// against `reference` ("its peak"), if it calls for one.
pub fn leftover(energy_db: f64, ended: Ended, reference: &str) -> Option<String> {
    // Nothing was excited, or nothing is left.
    if !energy_db.is_finite() {
        return None;
    }
    let remedy = match ended {
        Ended::TimeLimit => "turn on extrapolation or raise the time limit",
        Ended::Duration => "lengthen the duration, or stop on energy decay",
    };
    let when = match ended {
        Ended::TimeLimit => "at the time limit",
        Ended::Duration => "when the run's duration ended",
    };
    // Within a decibel of the peak, the field had not started to decay.
    let left = if energy_db > -1.0 {
        format!("the energy had not yet fallen from {reference}")
    } else {
        format!(
            "the energy had fallen only {:.1} dB below {reference}",
            -energy_db
        )
    };
    if energy_db > UNRELIABLE_DB {
        Some(format!(
            "{left} {when}: the spectra are of a truncated signal and unreliable near \
             resonances; {remedy}"
        ))
    } else if energy_db > TRUNCATION_DB {
        Some(format!(
            "{left} {when}: the spectra are of a truncated signal, sharp resonances broadened \
             and rippled; {remedy}"
        ))
    } else if ended == Ended::TimeLimit {
        Some(format!(
            "the energy had fallen {:.1} dB below {reference} at the time limit, short of \
             the decay level; the spectra are barely affected",
            -energy_db
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_truncated_runs_warning_reads_as_touchstone_readers_look_for_it() {
        use odezva_core::data::part_model::TRUNCATED_RUN;

        for energy in [-0.0, -10.0, -30.0] {
            for ended in [Ended::Duration, Ended::TimeLimit] {
                let warning = leftover(energy, ended, "its peak").unwrap();
                assert!(warning.contains(TRUNCATED_RUN), "{warning}");
            }
        }
    }

    #[test]
    fn leftover_energy_is_graded_by_how_much_remains() {
        assert!(
            leftover(-10.0, Ended::Duration, "its peak")
                .unwrap()
                .contains("only 10.0 dB below its peak")
        );
        assert!(
            leftover(-0.0, Ended::TimeLimit, "its peak")
                .unwrap()
                .starts_with("the energy had not yet fallen from its peak at the time limit")
        );
        assert!(
            leftover(-30.0, Ended::TimeLimit, "its peak")
                .unwrap()
                .contains("broadened")
        );
        assert!(
            leftover(-50.0, Ended::TimeLimit, "its peak")
                .unwrap()
                .contains("barely")
        );
        assert_eq!(leftover(-50.0, Ended::Duration, "its peak"), None);
        assert_eq!(leftover(f64::NAN, Ended::Duration, "its peak"), None);
    }

    #[test]
    fn a_plane_waves_decay_is_measured_once_it_has_passed() {
        // The pulse passes at 1 J; the scatterer keeps 0.1 J when it has.
        let mut energy = Energy::new(1.0, Some(2.0));
        energy.record(1.5, 1.0);
        assert!(!energy.decayed(1.5, 1e-4));
        energy.record(2.0, 0.1);
        assert_eq!(
            energy.reference(),
            "its level once the plane wave had passed"
        );
        assert!(!energy.decayed(2.0, 1e-4), "decayed as it passed");
        energy.record(3.0, 2e-5);
        assert!((energy.db() + 36.99).abs() < 0.01, "{}", energy.db());
        assert!(!energy.decayed(3.0, 1e-4), "decayed against the pulse");
        energy.record(4.0, 1e-5);
        assert!(energy.decayed(4.0, 1e-4));
        // Without one the peak is the reference, past the drives.
        let mut energy = Energy::new(1.0, None);
        energy.record(0.5, 1.0);
        energy.record(2.0, 1e-5);
        assert_eq!(energy.reference(), "its peak");
        assert!(energy.decayed(2.0, 1e-4));
        // Nothing scattered: nothing to wait for; little, 20 dB past the
        // level.
        let mut energy = Energy::new(1.0, Some(2.0));
        energy.record(1.0, 1.0);
        energy.record(2.5, 0.0);
        assert!(energy.decayed(2.5, 1e-4));
        let mut energy = Energy::new(1.0, Some(2.0));
        energy.record(1.0, 1.0);
        energy.record(2.0, 1e-6);
        energy.record(3.0, 2e-6);
        assert!(!energy.decayed(3.0, 1e-4));
        energy.record(4.0, 1e-6);
        assert!(energy.decayed(4.0, 1e-4));
    }
}
