//! Activity on the ship's own clock. Each historical snapshot carries only
//! what had happened by then, even if the observer is light-hours away.
use crate::params::HEAT_DUMP_SIGNATURE;

pub const SILENT_MAX_G: f64 = 5.0;
pub const SILENT_HEAT_LIMIT: f64 = 0.85;
pub const SILENT_HEAT_PER_S: f64 = 1.0 / 1200.0;
pub const RESIDUE_HALF_LIFE_S: f64 = 90.0;
pub const LAUNCH_EF: f64 = 0.32;
const PING_EF: f64 = 1.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Activity {
    pub ping_at: Option<f64>,
    pub vent_at: Option<f64>,
    /// The offensive volley a visible flash can announce. Interceptors only add residue.
    pub(crate) volley_at: Option<f64>,
    launches: Option<(f64, f64)>,
}

impl Activity {
    pub fn launch(&mut self, t: f64) {
        // Adding to the decayed sum is equivalent to tracking every round.
        // A new shot adds one share, it never refreshes the old ones.
        self.launches = Some((t, self.residue(t) + LAUNCH_EF));
    }

    pub fn residue(self, t: f64) -> f64 {
        self.launches
            .filter(|(at, _)| t >= *at)
            .map_or(0., |(at, amount)| {
                amount * ((at - t) / RESIDUE_HALF_LIFE_S).exp2()
            })
    }

    pub fn flash(at: Option<f64>, t: f64) -> f64 {
        // Stay at peak through one complete sampling interval.
        at.filter(|&at| t >= at)
            .map_or(0., |at| ((at + 50. - t) / 40.).clamp(0., 1.).powi(2))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signature {
    Dark,
    Dim,
    Bright,
    Flare,
    Blazing,
}

impl Signature {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "DARK",
            Self::Dim => "DIM",
            Self::Bright => "BRIGHT",
            Self::Flare => "FLARE",
            Self::Blazing => "BLAZING",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EmissivityFactors {
    pub visibility_multiplier: f64,
    pub thrust_percent: f64,
    pub heat_fraction: f64,
    pub dumping: bool,
    pub size: f64,
    pub stealth: f64,
    pub ecm_on: bool,
    pub silent: bool,
    pub stationary: bool,
    pub ping: f64,
    pub vent: f64,
    pub launch_residue: f64,
    pub beam_glow: f64,
}

impl EmissivityFactors {
    pub fn direction_active(self) -> bool {
        self.thrust_percent > 1.0
            || self.dumping
            || (!self.silent && self.heat_fraction > 0.1)
            || self.flash_ef() > 0.04
    }

    pub fn flash_ef(self) -> f64 {
        PING_EF * self.ping + 3. * self.vent + self.launch_residue + 0.8 * self.beam_glow
    }

    pub fn value(self) -> f64 {
        let hull = (self.size / 10.).max(0.) * (1. - self.stealth.clamp(0., 100.) / 100.);
        let heat = (1. + self.heat_fraction)
            * if self.dumping {
                HEAT_DUMP_SIGNATURE
            } else {
                1.
            };
        let load = self.thrust_percent.clamp(0., 150.) / 100.;
        let idle = if self.stationary {
            1.
        } else if self.silent {
            0.035
        } else {
            0.20 + 0.35 * self.heat_fraction.min(1.)
        };
        let drive = 4.0 * load.powf(1.25);
        // Open radiators stay conspicuous even after the drive cuts out.
        let output = if self.dumping {
            (idle + drive).max(1.)
        } else {
            idle + drive
        };
        let steady = hull * output * heat * if self.ecm_on { 1.5 } else { 1. };
        // Silent running can mask the hull but cannot erase a recent flash.
        self.visibility_multiplier.max(0.) * (steady + self.flash_ef())
    }

    pub fn state(self) -> Signature {
        if self.dumping {
            Signature::Blazing
        } else if self.flash_ef() >= 0.25 {
            Signature::Flare
        } else if self.value() >= 0.55 {
            Signature::Bright
        } else if self.direction_active() || self.ecm_on || self.value() >= 0.15 {
            Signature::Dim
        } else {
            Signature::Dark
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launches_stack_and_fade_independently() {
        let mut history = Activity::default();
        for _ in 0..4 {
            history.launch(3.);
        }
        assert_eq!(history.residue(2.), 0.);
        assert_eq!(history.residue(3.), 4. * LAUNCH_EF);
        history.launch(3. + RESIDUE_HALF_LIFE_S);
        assert_eq!(history.residue(3. + RESIDUE_HALF_LIFE_S), 3. * LAUNCH_EF);
        assert_eq!(
            history.residue(3. + 2. * RESIDUE_HALF_LIFE_S),
            1.5 * LAUNCH_EF
        );
    }
}
