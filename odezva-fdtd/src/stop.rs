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

/// How a run ended without its energy decaying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The energy-decay stop's time limit, short of its level.
    TimeLimit,
    /// The duration stop.
    Duration,
}

/// The warning for a run that ended with `energy_db` (against its peak)
/// left in the domain, if it calls for one.
pub fn leftover(energy_db: f64, ended: Ended) -> Option<String> {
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
        "the energy had not yet fallen from its peak".to_string()
    } else {
        format!(
            "the energy had fallen only {:.1} dB below its peak",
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
            "the energy had fallen {:.1} dB below its peak at the time limit, short of the \
             decay level; the spectra are barely affected",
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
    fn leftover_energy_is_graded_by_how_much_remains() {
        assert!(
            leftover(-10.0, Ended::Duration)
                .unwrap()
                .contains("only 10.0 dB below its peak")
        );
        assert!(
            leftover(-0.0, Ended::TimeLimit)
                .unwrap()
                .starts_with("the energy had not yet fallen from its peak at the time limit")
        );
        assert!(
            leftover(-30.0, Ended::TimeLimit)
                .unwrap()
                .contains("broadened")
        );
        assert!(
            leftover(-50.0, Ended::TimeLimit)
                .unwrap()
                .contains("barely")
        );
        assert_eq!(leftover(-50.0, Ended::Duration), None);
        assert_eq!(leftover(f64::NAN, Ended::Duration), None);
    }
}
