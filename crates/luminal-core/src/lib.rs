//! Luminal simulation core. Pure and deterministic: no I/O, rendering or wall clock.

pub mod autopilot;
pub mod celestial;
pub mod kinematics;
pub mod lightcone;
pub mod mind;
pub mod missile;
pub mod params;
pub mod rng;
pub mod route;
pub mod scenario;
pub mod sol;
pub mod scheduler;
pub mod sensors;
pub mod signature;
pub mod session;
pub mod units;
pub mod world;
pub mod thermal;
pub mod doctrine;
pub mod damage;

#[cfg(test)]
mod calver;
