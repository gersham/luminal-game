//! Own emissions only. No observer information enters the meter.
use super::*;
use luminal_core::signature::{
    RESIDUE_HALF_LIFE_S, SILENT_HEAT_LIMIT, SILENT_HEAT_PER_S, SILENT_MAX_G, Signature,
};
use sensors::EmissivityFactors;

fn activity(ef: EmissivityFactors, shaded: bool) -> &'static str {
    if ef.dumping {
        "DUMP"
    } else if ef.vent > 0.01 {
        "VENT"
    } else if ef.ping > 0.01 {
        "PING"
    } else if ef.launch_residue >= 0.04 {
        "SALVO"
    } else if ef.beam_glow > 0.01 {
        "BEAM"
    } else if ef.thrust_percent > 1. {
        "DRIVE"
    } else if ef.silent {
        "SILENT"
    } else if ef.heat_fraction > 0.1 {
        "HEAT"
    } else if ef.ecm_on {
        "ECM"
    } else if shaded {
        "SHADE"
    } else {
        "COAST"
    }
}

pub(super) fn meter(p: &Painter, left: f32, y: f32, ef: EmissivityFactors, shaded: bool) {
    let state = ef.state();
    let color = match state {
        Signature::Dark => FRIEND,
        Signature::Dim => pal().accent,
        Signature::Bright => pal().warm,
        Signature::Flare => Color32::from_rgb(255, 142, 84),
        Signature::Blazing => DANGER,
    };
    // Compress the upper end so an individual flash still visibly lifts
    // the meter while a large salvo has room to build up.
    let level = (1. + (ef.value() * 8.).ln_1p() * 2.1).clamp(1., 10.) as f32;
    for i in 0..10 {
        let h = 3. + i as f32 * 0.85;
        let r = Rect::from_min_size(
            Pos2::new(left + i as f32 * 4., y + 5. - h),
            EVec2::new(2.7, h),
        );
        let intensity = (level - i as f32).clamp(0., 1.);
        p.rect_filled(r, 0.6, fx::mix(pal().edge, color, intensity));
    }
    p.text(
        Pos2::new(left + 46., y),
        Align::LEFT_CENTER,
        state.label(),
        mono(10.5),
        color,
    );
    p.text(
        Pos2::new(left + 141., y),
        Align::RIGHT_CENTER,
        activity(ef, shaded),
        mono(9.5),
        pal().text,
    );
}

pub(super) fn detail(ship: &BodyView, shaded: bool) -> String {
    let ef = ship.emissivity;
    let mut notes = vec![format!(
        "Signature  ·  {}  {:.2}×",
        ef.state().label(),
        ef.value()
    )];
    if ef.silent {
        notes.push(format!(
            "Silent running  ·  {} until forced vent",
            remaining(ship)
        ));
    }
    if ef.ping > 0. {
        notes.push("Ping flare".into());
    }
    if ef.vent > 0. {
        notes.push("Forced vent after silent running".into());
    }
    if ef.launch_residue >= 0.005 {
        notes.push(format!(
            "Missile residue  +{:.2}×  ·  halves every {RESIDUE_HALF_LIFE_S:.0}s",
            ef.launch_residue
        ));
    }
    if ef.beam_glow > 0. {
        notes.push("Beam afterglow".into());
    }
    if ef.thrust_percent > 0. {
        notes.push(format!("Drive  {:.1} g", ship.thrust.length() / G0));
    }
    if ef.ecm_on {
        notes.push("ECM active".into());
    }
    if ef.dumping || ef.heat_fraction > 0.01 {
        notes.push(format!(
            "{}  ·  {:.0}% heat",
            if ef.dumping {
                "Radiators open"
            } else {
                "Stored heat"
            },
            ef.heat_fraction * 100.
        ));
    }
    if shaded {
        notes.push("Stellar shade  ·  half signature".into());
    }
    notes.push("A dark ship can still be seen up close or in a ping.".into());
    notes.join("\n")
}

fn remaining(ship: &BodyView) -> String {
    let left = (SILENT_HEAT_LIMIT - ship.thermal.heat_fraction()).max(0.);
    fmt_time(left / SILENT_HEAT_PER_S)
}

pub(super) fn silent_help(ship: &BodyView) -> String {
    let action = if ship.controls.emcon.is_some() {
        format!(
            "Release silent running  [Q]\nUp to {} before forced vent. Ping or jump breaks silence.",
            remaining(ship)
        )
    } else if ship.thermal.dumping || ship.thermal.heat_fraction() >= SILENT_HEAT_LIMIT {
        "Silent running unavailable. Stop dumping and cool below 85%.".into()
    } else {
        format!(
            "Silent running  [Q]  ·  up to {}\nCoast, hold fire and suspend automatic pings, ECM and screens.",
            remaining(ship)
        )
    };
    format!(
        "{action}\nNew courses are limited to {SILENT_MAX_G:.0} g. At 85% heat the ship vents and flares.\nRecent launches remain visible on the signature meter."
    )
}
