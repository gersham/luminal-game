//! Every tunable value, tagged with its commitment level (GAME_MECHANICS.md §1).
//!
//! `Established` values are explicit design choices. `Proposal` values are working
//! interpretations from the design discussion. `Placeholder` values were chosen to get
//! a prototype running and carry no design authority.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commitment {
    Established,
    Proposal,
    Placeholder,
}

#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub key: &'static str,
    pub value: f64,
    pub unit: &'static str,
    pub commitment: Commitment,
    pub note: &'static str,
}

use Commitment::*;

/// Temporarily disabled for gameplay tuning; retain probe implementation/tests.
pub const PROBES_ENABLED: bool = false;
pub const MISSILE_ACTIVE_RANGE_LS: f64 = 5.0;
pub const MISSILE_ACTIVE_LEAD_S: f64 = 60.0;
pub const MISSILE_SEARCH_HALF_ANGLE: f64 = 0.17453292519943295; // ten degrees
pub const MISSILE_BLIND_SEARCH_S: f64 = 30.0;

pub const INTERCEPTOR_RANGE_LS:Param=Param {key:"interceptor.range",value:30.0,unit:"ls",commitment:Established,note:"Outer radius of the interceptor ring on the plot."};
pub const INTERCEPTOR_BURN_S:Param=Param {key:"interceptor.burn",value:180.0,unit:"s",commitment:Proposal,note:"Three-minute boost retained; added coast endurance extends reach without forcing excessive encounter speed."};
pub const INTERCEPTOR_ACCEL_G:Param=Param {key:"interceptor.acceleration",value:3000.0,unit:"g",commitment:Proposal,note:"Lightweight defensive round has twice offensive-missile acceleration for terminal correction."};
pub const INTERCEPTOR_LIFETIME_S:Param=Param {key:"interceptor.endurance",value:INTERCEPTOR_RANGE_LS.value*crate::units::LIGHT_SECOND/(INTERCEPTOR_ACCEL_G.value*crate::units::G0*INTERCEPTOR_BURN_S.value)+0.5*INTERCEPTOR_BURN_S.value,unit:"s",commitment:Proposal,note:"Endurance follows the displayed interceptor ring."};
pub const INTERCEPTOR_LAUNCH_INTERVAL_S:Param=Param {key:"interceptor.launch_interval",value:1.0,unit:"s",commitment:Proposal,note:"Dedicated automatic defensive launcher cadence."};
pub const INTERCEPTOR_GUIDE_S:Param=Param {key:"interceptor.guidance",value:0.1,unit:"s",commitment:Placeholder,note:"Local seeker and lateral guidance cadence."};
pub const INTERCEPTOR_KILL_RADIUS_KM:Param=Param {key:"interceptor.kill_radius",value:100.0,unit:"km",commitment:Placeholder,note:"Abstract short-range interceptor fragmentation envelope, then velocity-dependent hit roll."};
pub const INTERCEPTOR_HALF_SPEED_C:Param=Param {key:"interceptor.half_speed",value:0.25,unit:"c",commitment:Proposal,note:"Half the base 60% kill probability at this encounter speed; tuned for long-range missile defence."};
pub const INTERCEPTOR_MAX_SPEED_C:Param=Param {key:"interceptor.max_speed",value:0.5,unit:"c",commitment:Proposal,note:"No engagement or kill probability at or above this encounter speed."};

pub const PD_RATE_HZ: Param=Param {key:"point_defence.rate",value:0.5,unit:"shots/s",commitment:Established,note:"Station rate. Transports cycle at half this rate and warships at one fifth."};
pub const PD_PASS_KILL_CHANCE:Param=Param {key:"point_defence.pass_kill_chance",value:0.5,unit:"probability",commitment:Proposal,note:"Nominal cumulative laser kill chance across a complete unsaturated approach, before thermal and subsystem limits."};
pub const PD_LASER_MAX_RANGE_LS: Param=Param {key:"point_defence.laser_last_ditch_range",value:6.0,unit:"ls",commitment:Proposal,note:"The 6 LS game range and slower recharge keep the nominal full-pass stop chance at 50%."};
pub const PD_MAX_RANGE_LS: Param=Param {key:"point_defence.max_range",value:INTERCEPTOR_RANGE_LS.value,unit:"ls",commitment:Proposal,note:"Interceptors and lasers have separate range limits."};
pub const PD_SENSOR_NOISE_FLOOR: Param=Param {key:"point_defence.sensor_noise_floor",value:1e-22,unit:"W/m²",commitment:Proposal,note:"Local missile contacts still require working sensors and light travel time."};
pub const PD_FLASH_W: Param=Param {key:"point_defence.flash",value:1e9,unit:"W",commitment:Placeholder,note:"Detectable signature of a point-defence discharge; dedicated emplacement power is not yet in the offensive beam capacitor model."};

pub const TRANSPORT_EMISSION_FACTOR: Param=Param {key:"signature.transport_baseline",value:1.0,unit:"x",commitment:Established,note:"Transport fixed emission baseline; drive and screen radiation added separately."};
pub const FRIGATE_EMISSION_FACTOR: Param=Param {key:"signature.frigate_baseline",value:0.5,unit:"x",commitment:Established,note:"Stealth frigate fixed emission baseline."};
pub const STATION_EMISSION_FACTOR: Param=Param {key:"signature.station_baseline",value:2.0,unit:"x",commitment:Established,note:"Station fixed emission baseline."};

pub const MISSILE_ACTIVE_INTERVAL_S: Param = Param {
    key: "missile.active_interval", value: 1.0, unit: "s", commitment: Proposal,
    note: "Terminal seeker ping interval; no active emission before terminal flight.",
};

pub const STATION_PING_INTERVAL_S: Param = Param {
    key: "station.ping_interval", value: 60.0, unit: "s", commitment: Established,
    note: "Autonomous lunar sensor station ping cadence; pulses hidden from player display.",
};

pub const SHIP_MAX_ACCEL_G: Param = Param {
    key: "ship.max_accel",
    value: 100.0,
    unit: "g",
    commitment: Established,
    note: "Ship maximum acceleration.",
};

pub const PROBE_MAX_ACCEL_G: Param = Param {
    key: "probe.max_accel",
    value: 20.0,
    unit: "g",
    commitment: Established,
    note: "Reconnaissance probes accelerate at 20 g. They are slow search craft.",
};

pub const PROBE_MASS_T: Param = Param {
    key: "probe.mass",
    value: 10.0,
    unit: "t",
    commitment: Established,
    note: "Probe class mass.",
};

pub const MISSILE_MAX_ACCEL_G: Param = Param {
    key: "missile.max_accel",
    value: 1500.0,
    unit: "g",
    commitment: Established,
    note: "Missile maximum acceleration.",
};

pub const MISSILE_MASS_KG: Param = Param {
    key: "missile.mass",
    value: 100.0,
    unit: "kg",
    commitment: Established,
    note: "Missile class mass. Launch vs impact mass not yet distinguished.",
};

pub const SCREEN_BUILD_TIME_S: Param = Param {
    key: "screen.build_time",
    value: 30000.0,
    unit: "s",
    commitment: Placeholder,
    note: "Eight hours twenty minutes from empty: 0.2 percentage points of field charge per minute.",
};


pub const SENSOR_FRAME_S: Param = Param {
    key: "sensor.frame_period",
    value: 10.0,
    unit: "s",
    commitment: Placeholder,
    note: "Sensor integration frame. Observations are produced and delivered on frame boundaries.",
};

pub const SIGNATURE_COLD_W: Param = Param {
    key: "signature.cold",
    value: 5.0e3,
    unit: "W",
    commitment: Placeholder,
    note: "Isotropic emission of a ship with drive and screen off (waste heat).",
};

pub const SIGNATURE_DRIVE_W_PER_G: Param = Param {
    key: "signature.drive_per_g",
    value: 5.0e8,
    unit: "W/g",
    commitment: Placeholder,
    note: "Additional isotropic emission per g of thrust. Drive physics not yet modelled.",
};

pub const PASSIVE_NOISE_FLOOR: Param = Param {
    key: "passive.noise_floor",
    value: (SIGNATURE_COLD_W.value + 10.0 * SIGNATURE_DRIVE_W_PER_G.value)
        / (4.0 * std::f64::consts::PI * crate::units::AU * crate::units::AU * 1e4 * 9.0),
    unit: "W/m²",
    commitment: Placeholder,
    note: "Passive localization: 75% per frame at 0.1 AU for a 10g reference ship. No own-screen glare yet.",
};

pub const PASSIVE_DETECT_SNR: Param = Param {
    key: "passive.detect_snr",
    value: 3.0,
    unit: "",
    commitment: Placeholder,
    note: "Minimum SNR for a passive detection in one frame.",
};

pub const PASSIVE_BEARING_SIGMA: Param = Param {
    key: "passive.bearing_sigma",
    value: 1.0e-4,
    unit: "rad",
    commitment: Placeholder,
    note: "Passive localization bearing error at SNR 1; scales as 1/sqrt(SNR).",
};

pub const ACTIVE_PING_POWER_W: Param = Param {
    key: "active.ping_power",
    value: 1.0e12,
    unit: "W",
    commitment: Placeholder,
    note: "Effective isotropic power of a single player-commanded active ping.",
};

pub const ACTIVE_CROSS_SECTION_M2: Param = Param {
    key: "active.cross_section",
    value: 1.0e4,
    unit: "m²",
    commitment: Placeholder,
    note: "Radar-style cross-section of a ship for echo strength.",
};

pub const ACTIVE_NOISE_FLOOR: Param = Param {
    key: "active.noise_floor",
    value: ACTIVE_PING_POWER_W.value * ACTIVE_CROSS_SECTION_M2.value
        / (16.0 * std::f64::consts::PI * std::f64::consts::PI
            * crate::units::AU * crate::units::AU * crate::units::AU * crate::units::AU * 1e12 * 9.0),
    unit: "W/m²",
    commitment: Placeholder,
    note: "75% active ranging chance per return at 1 AU for the reference cross-section.",
};

pub const DIRECTION_RANGE_RATIO: Param = Param {
    key: "direction.range_ratio", value: 100.0, unit: "", commitment: Established,
    note: "Direction finding reaches 10 AU when passive localization reaches 0.1 AU.",
};
pub const ACTIVE_EXPOSURE_RANGE: Param = Param {
    key: "active.exposure_range_multiplier", value: 10.0, unit: "", commitment: Established,
    note: "A ping exposes the emitter at ten times its passive and direction-finding ranges. Inside the boosted passive-lock range that is a position; farther out it stays a bearing. Class is not on the pulse. Travels at c.",
};
pub const PASSIVE_RANGE_FRACTION: Param = Param {
    key: "passive.range_sigma_fraction", value: 0.001, unit: "", commitment: Proposal,
    note: "TL7 passive localization range error at SNR 1 as a fraction of range; a sensor abstraction, not brightness-derived exact range.",
};
pub const DIRECTION_BEARING_SIGMA: Param = Param {
    key: "direction.bearing_sigma", value: 0.03, unit: "rad", commitment: Placeholder,
    note: "Direction-only bearing error at SNR 1.",
};
pub const CONTACT_AGE_LIMIT_S: Param = Param {
    key: "display.contact_age_limit", value: 3600.0, unit: "s", commitment: Placeholder,
    note: "Contact age ring reaches its maximum size after one hour.",
};
pub const CONTACT_RING_MAX_PX: Param = Param {
    key: "display.contact_ring_max", value: 40.0, unit: "px", commitment: Placeholder,
    note: "Maximum on-map age ring radius; does not cap the track's actual uncertainty.",
};
pub const CONTACT_RING_MIN_RANGE_LS: Param = Param {
    key: "display.contact_ring_min_range", value: 60.0, unit: "ls", commitment: Established,
    note: "Only show contact uncertainty rings at least this far from the nearest friendly ship.",
};
pub const FLYBY_HORIZON_S: Param = Param {
    key: "autopilot.flyby_horizon", value: 30.0 * 86400.0, unit: "s", commitment: Placeholder,
    note: "Maximum lookahead for the full-thrust flyby encounter solver.",
};

pub const ACTIVE_BEARING_SIGMA: Param = Param {
    key: "active.bearing_sigma",
    value: 1.0e-4,
    unit: "rad",
    commitment: Placeholder,
    note: "Echo bearing error at SNR 1; scales as 1/sqrt(SNR). Far finer than passive: the ping is a known, coherent pulse.",
};

pub const ACTIVE_RANGE_SIGMA_KM: Param = Param {
    key: "active.range_sigma",
    value: 1.0,
    unit: "km",
    commitment: Placeholder,
    note: "Echo range error at SNR 1; scales as 1/sqrt(SNR).",
};

pub const TRACK_MANEUVER_G: Param = Param {
    key: "track.maneuver_accel",
    value: 10.0,
    unit: "g",
    commitment: Placeholder,
    note: "Unmodelled target acceleration assumed by trackers (process noise).",
};

pub const MISSILE_DELTA_V_KMS: Param = Param {
    key: "missile.delta_v",
    value: 55_000.0,
    unit: "km/s",
    commitment: Placeholder,
    note: "LRM acceleration-integral fuel budget; SRMs carry 40000 km/s. Ships are reactionless and unlimited.",
};

pub const MISSILE_BURN_FRACTION: Param = Param {
    key: "missile.burn_fraction",
    value: 42_060.5/55_000.0,
    unit: "",
    commitment: Placeholder,
    note: "LRM initial boost allocation: 0.4 AU from rest at 1500g.",
};

pub const MISSILE_RESERVE_FRACTION: Param = Param {
    key: "missile.terminal_reserve",
    value: 0.3,
    unit: "",
    commitment: Placeholder,
    note: "Legacy reference allocation; physical flight uses Payload boost and correction budgets.",
};

pub const MISSILE_TERMINAL_S: Param = Param {
    key: "missile.terminal_time",
    value: 60.0,
    unit: "s",
    commitment: Placeholder,
    note: "Planning horizon for uncertainty corrections; actual seekers switch by terminal range.",
};

pub const MISSILE_SEEKER_NOISE_FLOOR: Param = Param {
    key: "missile.seeker_noise_floor",
    value: 7.4e-15,
    unit: "W/m²",
    commitment: Placeholder,
    note: "Terminal bearing seeker: a 25 kW cold target reaches SNR 3 near 1 light-second. Prototype calibration, not a full warship ranging array.",
};

pub const MISSILE_SIGHT_LS: Param = Param {
    key: "missile.sight",
    value: 45.0,
    unit: "ls",
    commitment: Proposal,
    note: "Outer limit for a new passive missile marker. A cold round may stay hidden closer in.",
};

pub const MISSILE_PING_LS: Param = Param {
    key: "missile.ping_sight",
    value: 150.0,
    unit: "ls",
    commitment: Proposal,
    note: "Full-strength ping can reveal a missile ahead of the passive warning band.",
};

pub const MISSILE_SIGNATURE_COLD_W: Param = Param {
    key: "missile.signature_cold",
    value: 5.0e2,
    unit: "W",
    commitment: Placeholder,
    note: "Missile emission when coasting.",
};

pub const MISSILE_DRIVE_W_PER_G: Param = Param {
    key: "missile.drive_per_g",
    value: 5.0e7,
    unit: "W/g",
    commitment: Placeholder,
    note: "Missile drive emission per g: a full 1,000 g burn shines like a ship at 100 g. Missiles are bright.",
};

pub const MAGAZINE_CRUISER: Param = Param {
    key: "magazine.cruiser",
    value: 20.0,
    unit: "missiles/type",
    commitment: Established,
    note: "Legacy constructor magazine; scenario and class loadout tables override both payloads.",
};

pub const MAGAZINE_FRIGATE: Param = Param {
    key: "magazine.frigate",
    value: 20.0,
    unit: "missiles/type",
    commitment: Established,
    note: "Legacy constructor magazine. A fitted frigate carries 14 SRMs and 12 LRMs. Transports carry none.",
};

pub const MISSILE_LAUNCH_INTERVAL_S: Param = Param {
    key: "missile.launch_interval", value: 60.0, unit: "s", commitment: Established,
    note: "One LRM volley per game minute.",
};
pub const SRM_LAUNCH_INTERVAL_S:Param=Param {key:"missile.srm_launch_interval",value:30.0,unit:"s",commitment:Established,note:"One SRM volley per half game minute."};

pub const SHIP_RADIUS_KM: Param = Param {
    key: "ship.radius",
    value: 0.1,
    unit: "km",
    commitment: Placeholder,
    note: "Physical size for kinetic and beam hits.",
};

pub const SCREEN_CAPACITY_J: Param = Param {
    key: "screen.capacity",
    value: 4.5e14,
    unit: "J",
    commitment: Placeholder,
    note: "Rated established-field energy capacity; partial fields have proportionally less headroom, and stored energy radiates thermally.",
};

pub const HULL_INTEGRITY_J: Param = Param {
    key: "hull.integrity",
    value: 2.0e14,
    unit: "J",
    commitment: Placeholder,
    note: "Full hull energy budget; ablative armour adds an equal initial budget.",
};

pub const KINETIC_SHOT_MASS_KG: Param = Param {
    key: "payload.kinetic_shot_mass",
    value: 1.0,
    unit: "kg",
    commitment: Placeholder,
    note: "Mass of shot that actually strikes: 4.5 TJ at 0.01c, 0.45 PJ at 0.1c.",
};

pub const KINETIC_PATTERN_KM: Param = Param {
    key: "payload.kinetic_pattern",
    value: 5000.0,
    unit: "km",
    commitment: Placeholder,
    note: "SRM shotgun proximity-burst envelope; local resolution begins at twice this distance, followed by the terminal accuracy roll.",
};

pub const MISSILE_NAV_DRIFT: Param = Param {
    key: "missile.nav_drift",
    value: 1.5e-4,
    unit: "",
    commitment: Placeholder,
    note: "Aim error per km flown (1σ per axis), reduced after seeded delivery trials. Long-range success depends on fresh tracking and terminal acquisition, not a universal hit percentage.",
};

pub const NUCLEAR_AOE_KM: Param = Param {
    key: "payload.nuclear_aoe",
    value: 29_979.0,
    unit: "km",
    commitment: Placeholder,
    note: "0.1 ls. The burst hits every ship within this distance of the detonation.",
};

pub const NUCLEAR_ENERGY_J: Param = Param {
    key: "payload.nuclear_energy",
    value: 3.0e14,
    unit: "J",
    commitment: Placeholder,
    note: "0.3 PJ from an LRM nuclear-pumped laser strike, before screen absorption.",
};


pub const LASER_POINTING_RAD: Param = Param {
    key: "payload.laser_pointing",
    value: 1.0e-7,
    unit: "rad",
    commitment: Placeholder,
    note: "Beam pointing jitter (1σ) through the laser's own optics: 30 m at 1 ls, growing with range.",
};


pub const MISSILE_SEEKER_FRAME_S: Param = Param {
    key: "missile.seeker_frame",
    value: 0.02,
    unit: "s",
    commitment: Placeholder,
    note: "Fastest seeker update. At high closing speed each look comes from farther out.",
};

pub const MISSILE_RESPONSE_S: Param = Param {
    key: "missile.response_time",
    value: 0.05,
    unit: "s",
    commitment: Placeholder,
    note: "Delay from seeker measurement to changed thrust.",
};

pub const MISSILE_SEEKER_BEARING_SIGMA: Param = Param {
    key: "missile.seeker_bearing_sigma",
    value: 1.0e-4,
    unit: "rad",
    commitment: Placeholder,
    note: "Seeker bearing error at SNR 1; scales as 1/sqrt(SNR). Far finer than a ship's wide-field passive array.",
};

pub const MISSILE_SEEKER_ANGLE_FLOOR: Param = Param {
    key: "missile.seeker_angle_floor",
    value: 3.0e-5,
    unit: "rad",
    commitment: Placeholder,
    note: "Pointing jitter: seeker bearings are never better than this. Proportional navigation multiplies the resulting rate noise by closing speed.",
};


pub const ALL: &[Param] = &[
    REINFORCEMENT_OFFSET_AU,
    GIANT_RADIUS_KM, GIANT_MASK_RADII, SOLAR_GLARE_CORE_RADII, SOLAR_GLARE_HALO_RADII, DEBRIS_FIELDS, DEBRIS_RADIUS_AU, DEBRIS_MIN_GAP_AU, FLARE_DURATION_S,
    DECOY_INVENTORY, DECOY_BURN_S, DECOY_MIN_G, DECOY_HULL_HP,
    PROBE_INVENTORY, PROBE_BURN_S, PROBE_SENSOR_FACTOR, PROBE_PING_INTERVAL_S,
    PASSIVE_SYSTEMATIC_FRACTION, ACTIVE_SYSTEMATIC_FRACTION, DIRECTION_SYSTEMATIC_RAD,
    SEEKER_RESOLVE_LS, SEEKER_FIX_INTERVAL_S, SEEKER_RANGE_SIGMA_KM,
    HOSTILE_PING_LIFETIME_S,
    PD_RATE_HZ, PD_PASS_KILL_CHANCE, PD_LASER_MAX_RANGE_LS, PD_MAX_RANGE_LS, PD_SENSOR_NOISE_FLOOR, PD_FLASH_W,
    INTERCEPTOR_RANGE_LS, INTERCEPTOR_BURN_S, INTERCEPTOR_LIFETIME_S,
    INTERCEPTOR_LAUNCH_INTERVAL_S, INTERCEPTOR_GUIDE_S, INTERCEPTOR_KILL_RADIUS_KM, INTERCEPTOR_ACCEL_G,
    INTERCEPTOR_HALF_SPEED_C, INTERCEPTOR_MAX_SPEED_C,
    TRANSPORT_EMISSION_FACTOR, FRIGATE_EMISSION_FACTOR, STATION_EMISSION_FACTOR,
    TRACK_STALE_S, TRACK_LOST_S, TRACK_VELOCITY_SIGMA, BEAM_CAPACITOR_J, REACTOR_W,
    BEAM_EFFICIENCY, BEAM_HEAT_LIMIT_J, HULL_COOLING_S,
      SCREEN_GLARE_W, TACTICAL_FRAME_S, BOT_PING_S, BOT_SALVO_S,
    SHIP_BEAM_ENERGY_J,
    SHIP_BEAM_AUTO_RANGE_LS,
    SHIP_BEAM_MIN_EXPECTED_J,
    BEAM_AIMED_RANGE_LS,
    BEAM_AIMED_ENERGY_FRACTION,
    BEAM_AIMED_SYSTEM_FACTOR,
    BEAM_AIMED_BIAS,
    SHIP_BEAM_RECHARGE_S,
    SHIP_BEAM_DIVERGENCE,
    SHIP_BEAM_POINTING_RAD,
    SHIP_MAX_ACCEL_G,
    PROBE_MAX_ACCEL_G,
    PROBE_MASS_T,
    MISSILE_MAX_ACCEL_G,
    MISSILE_MASS_KG,
    SCREEN_BUILD_TIME_S,

    SENSOR_FRAME_S,
    SIGNATURE_COLD_W,
    SIGNATURE_DRIVE_W_PER_G,
    PASSIVE_NOISE_FLOOR,
    DIRECTION_RANGE_RATIO,
    ACTIVE_EXPOSURE_RANGE,
    PASSIVE_RANGE_FRACTION,
    DIRECTION_BEARING_SIGMA,
    CONTACT_AGE_LIMIT_S,
    CONTACT_RING_MAX_PX,
    CONTACT_RING_MIN_RANGE_LS,
    FLYBY_HORIZON_S,
    PASSIVE_DETECT_SNR,
    PASSIVE_BEARING_SIGMA,
    ACTIVE_PING_POWER_W,
    ACTIVE_CROSS_SECTION_M2,
    ACTIVE_NOISE_FLOOR,
    ACTIVE_BEARING_SIGMA,
    ACTIVE_RANGE_SIGMA_KM,
    TRACK_MANEUVER_G,
    MISSILE_DELTA_V_KMS,
    MISSILE_BURN_FRACTION,
    MISSILE_RESERVE_FRACTION,
    MISSILE_TERMINAL_S,
    MISSILE_SEEKER_NOISE_FLOOR,
    MISSILE_SIGHT_LS, MISSILE_PING_LS, MISSILE_SIGNATURE_COLD_W,
    MISSILE_DRIVE_W_PER_G,
    MAGAZINE_CRUISER,
    MAGAZINE_FRIGATE,
    MISSILE_LAUNCH_INTERVAL_S,
    SRM_LAUNCH_INTERVAL_S,
    SHIP_RADIUS_KM,
    SCREEN_CAPACITY_J,
    HULL_INTEGRITY_J,
    KINETIC_SHOT_MASS_KG,
    KINETIC_PATTERN_KM,
    MISSILE_NAV_DRIFT,
    NUCLEAR_AOE_KM,
    NUCLEAR_ENERGY_J,
    LASER_POINTING_RAD,
    MISSILE_SEEKER_FRAME_S,
    MISSILE_ACTIVE_INTERVAL_S,
    MISSILE_RESPONSE_S,
    MISSILE_SEEKER_BEARING_SIGMA,
    MISSILE_SEEKER_ANGLE_FLOOR,
];

pub const TRACK_STALE_S: Param = Param { key: "track.stale", value: 20.0, unit: "s since receipt", commitment: Placeholder, note: "The last report remains live for two sensor frames." };
pub const HOSTILE_PING_LIFETIME_S: Param = Param { key: "sensor.hostile_ping_lifetime", value: TRACK_LOST_S.value, unit: "s since receipt", commitment: Established, note: "A ping mark expires with the last-known contact." };
pub const PASSIVE_SYSTEMATIC_FRACTION: Param = Param { key: "sensor.passive_systematic", value: 0.02, unit: "range fraction", commitment: Placeholder, note: "Persistent per-sensor contact range bias; repeated frames cannot average it away." };
pub const ACTIVE_SYSTEMATIC_FRACTION: Param = Param { key: "sensor.active_systematic", value: 0.002, unit: "range fraction", commitment: Placeholder, note: "Persistent active-range calibration floor, shrinking with distance and signal strength." };
pub const DIRECTION_SYSTEMATIC_RAD: Param = Param { key: "sensor.direction_systematic", value: 0.002, unit: "rad", commitment: Placeholder, note: "Persistent bearing calibration bias; triangulation retains an uncertainty floor." };
pub const SEEKER_RESOLVE_LS: Param = Param { key: "missile.resolve_range", value: 3.0, unit: "ls", commitment: Placeholder, note: "Within this envelope and sufficient SNR, the missile can form its own noisy local range/velocity solution." };
pub const SEEKER_FIX_INTERVAL_S: Param = Param { key: "missile.fix_interval", value: 0.1, unit: "s", commitment: Placeholder, note: "Independent local ranging integration, not every guidance iteration." };
pub const SEEKER_RANGE_SIGMA_KM: Param = Param { key: "missile.range_sigma", value: 0.1, unit: "km", commitment: Placeholder, note: "Local optical/TL7 ranging error at SNR 1; never an exact truth handoff." };
pub const PROBE_INVENTORY: Param = Param {key:"probe.inventory",value:3.0,unit:"per military ship",commitment:Established,note:"Three reconnaissance probes per military ship; transports, stations and other platforms carry none."};
pub const REINFORCEMENT_OFFSET_AU:Param=Param {key:"events.reinforcement_offset",value:0.3,unit:"AU",commitment:Placeholder,note:"A ship jumping in mid-mission arrives this far from its side's senior ship, moving with it."};
pub const GIANT_RADIUS_KM:Param=Param {key:"terrain.giant_radius",value:20_000.0,unit:"km",commitment:Placeholder,note:"A planet larger than this is warm and broad enough to hide a drive against."};
pub const GIANT_MASK_RADII:Param=Param {key:"terrain.giant_mask",value:4.0,unit:"disc radii",commitment:Placeholder,note:"A target within this many disc radii of a giant's direction, with the giant behind it, gives passive sensors a bearing at best."};
pub const SOLAR_GLARE_CORE_RADII:Param=Param {key:"terrain.solar_glare_core",value:6.0,unit:"apparent stellar radii",commitment:Placeholder,note:"A target within this many apparent radii of the star's direction, with the star behind it, is lost to passive sensors in the glare. Measured in apparent radii, so the zone narrows with distance from the star."};
pub const SOLAR_GLARE_HALO_RADII:Param=Param {key:"terrain.solar_glare_halo",value:18.0,unit:"apparent stellar radii",commitment:Placeholder,note:"Within this many apparent radii of the star's direction, with the star behind the target, a passive look loses one level to scattered starlight."};
pub const DEBRIS_FIELDS:Param=Param {key:"terrain.debris_fields",value:2.0,unit:"count",commitment:Placeholder,note:"Debris fields placed in the gaps between planetary orbits."};
pub const DEBRIS_RADIUS_AU:Param=Param {key:"terrain.debris_radius",value:0.25,unit:"AU",commitment:Placeholder,note:"Largest debris field radius. An active return from a target inside is an approximate position at best."};
pub const DEBRIS_MIN_GAP_AU:Param=Param {key:"terrain.debris_min_gap",value:0.4,unit:"AU",commitment:Placeholder,note:"Narrowest gap between two orbits that can hold a debris field."};
pub const FLARE_DURATION_S:Param=Param {key:"terrain.flare_duration",value:1_200.0,unit:"s",commitment:Placeholder,note:"How long a stellar flare dazzles a passive array once its light arrives. Every passive look loses one level."};
pub const DECOY_INVENTORY:Param=Param {key:"decoy.inventory",value:2.0,unit:"count",commitment:Placeholder,note:"Deception drones carried by each combatant. A convincing drive signature takes real power, so they are few."};
pub const DECOY_BURN_S:Param=Param {key:"decoy.burn",value:1_800.0,unit:"s",commitment:Placeholder,note:"A decoy holds its launch burn this long and is then expended."};
pub const DECOY_MIN_G:Param=Param {key:"decoy.min_burn",value:20.0,unit:"g",commitment:Placeholder,note:"A decoy released from a coasting ship still burns at least this hard. A cold decoy would deceive nobody."};
pub const DECOY_HULL_HP:Param=Param {key:"decoy.hull",value:5.0,unit:"HP",commitment:Placeholder,note:"A decoy is a drive and an emitter. Any hit ends it."};
pub const PROBE_BURN_S: Param = Param {key:"probe.burn",value:6.0*3_600.0,unit:"s",commitment:Placeholder,note:"Fixed-heading 20 g burn. The probe is expended at the aim point, or when this burn ends, whichever comes first."};
pub const PROBE_SENSOR_FACTOR: Param = Param {key:"probe.sensor_factor",value:0.01,unit:"power/SNR fraction",commitment:Placeholder,note:"Weaker passive arrays and active transmitter than a warship; local observations relay home at c."};
pub const PROBE_PING_INTERVAL_S: Param = Param {key:"probe.ping_interval",value:300.0,unit:"s",commitment:Placeholder,note:"After a probe detects a ship or station it has not resolved, it pulses on this interval to seek a range fix. A search with nothing unresolved stays silent."};
pub const SCREEN_GLARE_W: Param = Param { key: "screen.glare_reference", value: 1e12, unit: "W", commitment: Placeholder, note: "Local thermal emission at which effective sensor noise doubles." };
pub const TRACK_LOST_S: Param = Param { key: "track.lost", value: 60.0, unit: "s since receipt", commitment: Placeholder, note: "Remove the last-known marker and retain the contact designation." };
pub const TRACK_VELOCITY_SIGMA: Param = Param { key: "track.velocity_sigma", value: 100.0, unit: "km/s", commitment: Placeholder, note: "Velocity solution confidence threshold, in addition to multiple observations." };
pub const BEAM_CAPACITOR_J: Param = Param { key: "beam.capacitor", value: 4.5e14, unit: "J", commitment: Placeholder, note: "Stored reactor energy; beam input includes conversion losses." };
pub const REACTOR_W: Param = Param { key: "beam.reactor", value: 1.5e13, unit: "W", commitment: Placeholder, note: "Power allocated to recharging the beam capacitor." };
pub const BEAM_EFFICIENCY: Param = Param { key: "beam.efficiency", value: 0.5, unit: "fraction", commitment: Placeholder, note: "Remaining beam input becomes ship heat." };
pub const BEAM_HEAT_LIMIT_J: Param = Param { key: "beam.heat_limit", value: 1.5e17, unit: "J", commitment: Placeholder, note: "Hold fire before exceeding thermal storage limit." };
pub const HULL_COOLING_S: Param = Param { key: "thermal.cooling", value: 7200.0, unit: "s", commitment: Placeholder, note: "Shared ship heat reservoir passive cooling time constant." };
pub const TACTICAL_FRAME_S: Param = Param { key: "tactical.frame", value: 1.0, unit: "s", commitment: Placeholder, note: "Command delivery, telemetry and thermal update integration interval." };
pub const BOT_PING_S: Param = Param { key: "doctrine.ping_interval", value: 300.0, unit: "s", commitment: Placeholder, note: "Opponent pulse interval while seeking a firing solution." };
pub const BOT_SALVO_S: Param = Param { key: "doctrine.salvo_interval", value: 120.0, unit: "s", commitment: Placeholder, note: "Opponent interval between mixed-payload salvos." };

pub const SHIP_BEAM_AUTO_RANGE_LS: Param = Param {
    key: "ship_beam.auto_range", value: 6.0, unit: "ls", commitment: Placeholder,
    note: "Close-combat automatic engagement band. Automatic fire requires the minimum expected energy inside it, and a useful fraction beyond it. Main-beam coupling tapers to zero at 10 LS, including directed fire.",
};
pub const SHIP_BEAM_MIN_EXPECTED_J:Param=Param {key:"ship_beam.min_expected_energy",value:1e12,unit:"J",commitment:Proposal,note:"Automatic fire, including inside 6 LS, requires at least this expected coupled energy. Beyond 6 LS it also requires 5% of the pulse and transverse uncertainty within two beam radii."};

pub const BEAM_AIMED_RANGE_LS:Param=Param {key:"ship_beam.aimed_range",value:3.0,unit:"ls",commitment:Placeholder,note:"Beyond this a beam laid on a system group is fired at the hull instead. A drive or an array is a small aim point."};
pub const BEAM_AIMED_ENERGY_FRACTION:Param=Param {key:"ship_beam.aimed_energy_fraction",value:0.5,unit:"",commitment:Placeholder,note:"Share of the coupled pulse that lands when the beam is held on one system group. The rest is the price of the smaller aim point."};
pub const BEAM_AIMED_SYSTEM_FACTOR:Param=Param {key:"ship_beam.aimed_system_factor",value:2.0,unit:"x",commitment:Placeholder,note:"Subsystem-casualty exposure of an aimed pulse, relative to the same energy on the hull. With half the energy landing, the chance of a casualty is about that of an unaimed hit."};
pub const BEAM_AIMED_BIAS:Param=Param {key:"ship_beam.aimed_bias",value:0.75,unit:"",commitment:Placeholder,note:"Chance that a casualty from an aimed pulse falls inside the chosen group. Otherwise the usual lottery applies."};

pub const SHIP_BEAM_ENERGY_J: Param = Param {
    key: "ship_beam.pulse_energy", value: 7.5e13, unit: "J", commitment: Placeholder,
    note: "Emitted pulse energy, drawn from the capacitor with conversion losses into ship heat; intercepted energy enters the screen/hull model.",
};
pub const SHIP_BEAM_RECHARGE_S: Param = Param {
    key: "ship_beam.recharge", value: 5.0, unit: "s", commitment: Placeholder,
    note: "Minimum interval between ship beam pulses. Independent of the missile magazine.",
};
pub const SHIP_BEAM_DIVERGENCE: Param = Param {
    key: "ship_beam.divergence", value: 1.5e-7, unit: "rad", commitment: Placeholder,
    note: "Gaussian beam radius per distance. Coupling falls with spot area; additional smooth coupling taper applies from 6 to 10 LS.",
};
pub const SHIP_BEAM_POINTING_RAD: Param = Param {
    key: "ship_beam.pointing_sigma", value: 5e-8, unit: "rad", commitment: Placeholder,
    note: "Ship emitter pointing jitter, added to aim from the faction's delayed track.",
};

// Shared heat budget: a cold ship can sustain its rated maximum for one hour.
pub const SHIP_HEAT_LIMIT_J: f64 = 1e17;
pub const HEAT_BALANCED_THRUST: f64 = 0.5;
pub const SCREEN_IDLE_HEAT_FRACTION: f64 = 0.01;
pub const HEAT_FULL_BURN_S: f64 = 3600.0;
pub const HEAT_DUMP_RATE: f64 = 5.0;
pub const HEAT_DUMP_SIGNATURE: f64 = 10.0;
pub const PD_WASTE_HEAT_J: f64 = 5e12;
/// One full rated screen (protection 1) credits this fraction of a scale-1 tank.
pub const SCREEN_HEAT_TANK_FRACTION: f64 = 1.0 / 3.0;
/// One frigate beam shot credits this fraction of a scale-1 tank as waste heat.
pub const BEAM_SHOT_HEAT_FRACTION: f64 = 0.01;

/// Screen absorption is stored energy. Scale it into the shared tank at the credit site.
pub const fn screen_heat_multiplier() -> f64 {
    SHIP_HEAT_LIMIT_J * SCREEN_HEAT_TANK_FRACTION / SCREEN_CAPACITY_J.value
}

/// Beam waste is `energy * (1/efficiency - 1)` before this scale. Point defence stays unscaled.
pub const fn beam_waste_multiplier() -> f64 {
    let raw = SHIP_BEAM_ENERGY_J.value * (1.0 / BEAM_EFFICIENCY.value - 1.0);
    SHIP_HEAT_LIMIT_J * BEAM_SHOT_HEAT_FRACTION / raw
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys_are_unique() {
        let mut keys: Vec<_> = super::ALL.iter().map(|p| p.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), super::ALL.len());
    }
}
