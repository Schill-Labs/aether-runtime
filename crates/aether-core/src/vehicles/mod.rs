//! Fixed-step vehicle simulation in SI units. Local axes are right (+X), up
//! (+Y) and forward (+Z). The chassis pose is at the center of mass.

mod chassis;
mod definition;
mod drivetrain;
mod simulation;
mod suspension;
mod tyre;
mod world;

pub use chassis::{ChassisState, VehicleClock, VEHICLE_HZ};
pub use definition::{AccessPoint, ChassisDefinition, VehicleDefinition};
pub use drivetrain::{
    Differential, Drive, Drivetrain, Engine, Gearbox, VehicleInput, MIN_GEAR_TIME_S,
};
pub use simulation::{Vehicle, VehicleEvent, VehicleSnapshot};
pub use suspension::{AxleDefinition, Suspension, WheelDefinition, WheelState};
pub use tyre::{MagicFormula, Surface, TyreDefinition};
pub use world::{Buoyancy, Cast, CastHit, Overlap, ParryVehicleWorld, VehicleWorld};
