//! Chaos-style advanced physics suite (destruction, cloth, soft bodies, ragdolls, fields).
pub mod cloth;
pub mod debris;
pub mod destruct;
pub mod doc;
pub mod fields;
pub mod fracture;
pub mod geom;
pub mod material;
pub mod pool;
pub mod ragdoll;
pub mod scene;
pub mod solver;
pub mod soft;
pub mod worldcol;

pub use doc::{ChaosSceneDoc, ClothDoc, DestructibleDoc, DestructibleSource, SoftDoc};
pub use cloth::{AnalyticCollider, Cloth, ClothConfig, ClothStats};
pub use soft::{SoftBody, SoftConfig, SoftStats};
pub use ragdoll::{BoneDesc, Ragdoll, RagdollConfig, RagdollEvent, RagdollJoint, RagdollMode};
pub use fields::{Field, FieldFalloff, FieldKind, FieldSample, FieldShape, Noise};
pub use destruct::{DamageShape, DamageSpec, Destructible, DestructibleConfig, DestructStats, Falloff, LeafState};
pub use fracture::{AnchorRule, FractureAsset, FractureError, FractureParams, Pattern};
pub use material::{FractureBehavior, MaterialParams, MaterialPreset};
pub use pool::{Handle, Pool, PoolFull};
pub use scene::{ChaosConfig, ChaosError, ChaosEvent, ChaosScene, ChaosStats, DebrisParticle};

#[cfg(test)]
mod tests;
