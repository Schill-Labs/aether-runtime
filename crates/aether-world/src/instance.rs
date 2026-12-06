//! Expand reusable level templates into globally placed actors with stable instance paths.

use std::collections::{BTreeMap, BTreeSet};

use aether_diag::{codes::WP_INSTANCE, CodeInfo};
use glam::{DAffine3, DMat3};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{actor::ActorRecord, WorldError, WorldPos};

/// An affine transform in metres with column-major basis, allowing composed nonuniform scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub translation: WorldPos,
    pub basis: [[f64; 3]; 3],
}

impl Placement {
    pub const IDENTITY: Self = Self {
        translation: WorldPos::ZERO,
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    pub(crate) fn affine(self, code: &'static CodeInfo) -> Result<DAffine3, WorldError> {
        let basis = DMat3::from_cols_array_2d(&self.basis);
        let determinant = basis.determinant();
        if !self.translation.is_finite()
            || !determinant.is_finite()
            || determinant == 0.0
            || !basis.inverse().is_finite()
        {
            return Err(WorldError::new(
                code,
                "placement must be finite with an invertible basis",
            ));
        }
        Ok(DAffine3::from_mat3_translation(
            basis,
            self.translation.to_dvec3(),
        ))
    }

    fn from_affine(value: DAffine3) -> Self {
        Self {
            translation: WorldPos::from_dvec3(value.translation),
            basis: value.matrix3.to_cols_array_2d(),
        }
    }
}

/// A reference to a reusable template. An outer override applies to the entire subtree.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LevelInstance {
    pub id: Uuid,
    pub template: Uuid,
    pub placement: Placement,
    pub layer_override: Option<Uuid>,
}

impl LevelInstance {
    fn validate(&self) -> Result<(), WorldError> {
        if self.id.is_nil()
            || self.template.is_nil()
            || self.layer_override.is_some_and(|layer| layer.is_nil())
        {
            return Err(WorldError::new(
                &WP_INSTANCE,
                "instance, template and layer IDs must be non-nil",
            ));
        }
        self.placement.affine(&WP_INSTANCE)?;
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LevelTemplate {
    pub id: Uuid,
    pub actors: Vec<ActorRecord>,
    pub instances: Vec<LevelInstance>,
}

/// Stable runtime identity is the instance path together with the source actor UUID.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedActor<'a> {
    pub instance_path: Vec<Uuid>,
    pub source: &'a ActorRecord,
    pub placement: Placement,
    pub layer: Option<Uuid>,
}

#[derive(Default)]
pub struct LevelLibrary(BTreeMap<Uuid, LevelTemplate>);

impl LevelLibrary {
    pub fn insert(&mut self, mut level: LevelTemplate) -> Result<(), WorldError> {
        if level.id.is_nil() || self.0.contains_key(&level.id) {
            return Err(WorldError::new(
                &WP_INSTANCE,
                "duplicate or nil template ID",
            ));
        }
        level.actors.sort_unstable_by_key(|actor| actor.id);
        level.instances.sort_unstable_by_key(|instance| instance.id);
        let mut ids = BTreeSet::new();
        for actor in &level.actors {
            actor.validate()?;
            if !ids.insert(actor.id) {
                return Err(WorldError::new(
                    &WP_INSTANCE,
                    format!("duplicate member ID {}", actor.id),
                ));
            }
        }
        for instance in &level.instances {
            instance.validate()?;
            if !ids.insert(instance.id) {
                return Err(WorldError::new(
                    &WP_INSTANCE,
                    format!("duplicate member ID {}", instance.id),
                ));
            }
        }
        self.0.insert(level.id, level);
        Ok(())
    }

    /// Expand a root placement in stable depth-first order. The work limit counts both
    /// template visits and actor placements, including empty subtrees.
    pub fn expand(
        &self,
        root: &LevelInstance,
        max_nodes: usize,
    ) -> Result<Vec<PlacedActor<'_>>, WorldError> {
        root.validate()?;
        let mut remaining = max_nodes;
        let mut result = Vec::new();
        let mut path = Vec::new();
        let mut ancestors = BTreeSet::new();
        let mut stack = vec![(
            std::slice::from_ref(root).iter(),
            DAffine3::IDENTITY,
            None,
            None,
        )];
        while let Some((children, parent, parent_layer, _)) = stack.last_mut() {
            let Some(instance) = children.next() else {
                if let Some((_, _, _, Some(template))) = stack.pop() {
                    ancestors.remove(&template);
                    path.pop();
                }
                continue;
            };
            let level = self.0.get(&instance.template).ok_or_else(|| {
                WorldError::new(
                    &WP_INSTANCE,
                    format!("missing template {}", instance.template),
                )
            })?;
            if !ancestors.insert(level.id) {
                return Err(WorldError::new(
                    &WP_INSTANCE,
                    format!("level instance cycle at {}", level.id),
                ));
            }
            remaining = remaining
                .checked_sub(1)
                .and_then(|n| n.checked_sub(level.actors.len()))
                .ok_or_else(|| {
                    WorldError::new(&WP_INSTANCE, "level expansion exceeds node budget")
                })?;
            let transform = *parent * instance.placement.affine(&WP_INSTANCE)?;
            Placement::from_affine(transform).affine(&WP_INSTANCE)?;
            let layer = parent_layer.or(instance.layer_override);
            path.push(instance.id);
            for actor in &level.actors {
                let placement =
                    Placement::from_affine(transform * actor.placement.affine(&WP_INSTANCE)?);
                placement.affine(&WP_INSTANCE)?;
                result.push(PlacedActor {
                    instance_path: path.clone(),
                    source: actor,
                    placement,
                    layer: layer.or(actor.layer),
                });
            }
            stack.push((level.instances.iter(), transform, layer, Some(level.id)));
        }
        Ok(result)
    }
}
