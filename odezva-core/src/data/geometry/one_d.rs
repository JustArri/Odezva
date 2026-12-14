use crate::{
    data::{siv::StableIndexVector, units::Interval},
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Serialize};

/// An editable layer: its bounds as expression sources.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Layer {
    pub start: String,
    pub end: String,
}

impl Layer {
    pub fn new(start: impl Into<String>, end: impl Into<String>) -> Self {
        Self {
            start: start.into(),
            end: end.into(),
        }
    }
}

/// A layer as clients see it: its id and current bound sources.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct LayerInfo {
    pub id: usize,
    pub start: String,
    pub end: String,
}

/// 1D geometry bound to an [`Engine`]: each layer bound is an Engine
/// expression owned by this geometry.
///
/// Every layer operation creates, updates or deletes the layer's expressions,
/// so the Engine never keeps expressions of layers that no longer exist and a
/// layer's expression ids stay stable while it is edited.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CompiledGeometry1D {
    layers: StableIndexVector<CompiledLayer>,
}

impl CompiledGeometry1D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn layers(&self) -> &StableIndexVector<CompiledLayer> {
        &self.layers
    }

    /// Adds a layer and returns its id.
    pub fn add_layer(&mut self, layer: Layer, engine: &mut Engine) -> (usize, ChangeSet) {
        let (layer, changes) = CompiledLayer::create(layer, engine);
        (self.layers.push(layer), changes)
    }

    /// Replaces a layer's bounds in place, keeping its expression ids. Returns
    /// `None` when the layer does not exist.
    pub fn set_layer(&mut self, id: usize, layer: Layer, engine: &mut Engine) -> Option<ChangeSet> {
        let interval = *self.layers.get(id)?.interval();

        let mut changes = engine
            .set_expression(interval.start, layer.start)
            .expect("layer start expression disappeared");
        changes.merge(
            engine
                .set_expression(interval.end, layer.end)
                .expect("layer end expression disappeared"),
        );
        Some(changes)
    }

    /// Removes a layer and its expressions. Returns `None` when the layer does
    /// not exist.
    pub fn remove_layer(&mut self, id: usize, engine: &mut Engine) -> Option<ChangeSet> {
        let layer = self.layers.try_remove(id)?;
        Some(layer.delete(engine))
    }

    /// Replaces all layers, deleting the expressions of the old ones. The new
    /// layers get ids in iteration order, starting from 0.
    pub fn replace(
        &mut self,
        layers: impl IntoIterator<Item = Layer>,
        engine: &mut Engine,
    ) -> ChangeSet {
        let mut changes = ChangeSet::default();

        for (_, layer) in std::mem::take(&mut self.layers) {
            changes.merge(layer.delete(engine));
        }

        for layer in layers {
            let (layer, created) = CompiledLayer::create(layer, engine);
            changes.merge(created);
            self.layers.push(layer);
        }

        changes
    }

    /// All layers with their current sources, in id order.
    pub fn layer_infos(&self, engine: &Engine) -> Vec<LayerInfo> {
        let mut layers: Vec<_> = (&self.layers)
            .into_iter()
            .map(|(&id, layer)| layer.info(id, engine))
            .collect();
        layers.sort_unstable_by_key(|layer| layer.id);
        layers
    }

    pub fn layer_info(&self, id: usize, engine: &Engine) -> Option<LayerInfo> {
        Some(self.layers.get(id)?.info(id, engine))
    }

    /// Every expression id the layers own.
    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.layers
            .iter_values()
            .flat_map(|layer| [layer.interval.start, layer.interval.end])
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CompiledLayer {
    interval: Interval<ExpressionId>,
}

impl CompiledLayer {
    pub fn interval(&self) -> &Interval<ExpressionId> {
        &self.interval
    }

    fn create(layer: Layer, engine: &mut Engine) -> (Self, ChangeSet) {
        let (start, mut changes) = engine.create_expression(layer.start);
        let (end, end_changes) = engine.create_expression(layer.end);
        changes.merge(end_changes);
        (
            Self {
                interval: Interval { start, end },
            },
            changes,
        )
    }

    fn delete(self, engine: &mut Engine) -> ChangeSet {
        let mut changes = engine
            .delete_expression(self.interval.start)
            .expect("layer start expression disappeared");
        changes.merge(
            engine
                .delete_expression(self.interval.end)
                .expect("layer end expression disappeared"),
        );
        changes
    }

    fn info(&self, id: usize, engine: &Engine) -> LayerInfo {
        let source = |id| {
            engine
                .expression(id)
                .expect("layer expression disappeared")
                .source()
                .to_owned()
        };

        LayerInfo {
            id,
            start: source(self.interval.start),
            end: source(self.interval.end),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_edits_do_not_leak_engine_expressions() {
        let mut engine = Engine::default();
        let mut geometry = CompiledGeometry1D::new();

        let (id, _) = geometry.add_layer(Layer::new("0", "1"), &mut engine);
        let before = *geometry.layers().get(id).unwrap().interval();
        assert_eq!(engine.expressions().count(), 2);

        geometry
            .set_layer(id, Layer::new("0", "2"), &mut engine)
            .unwrap();
        assert_eq!(*geometry.layers().get(id).unwrap().interval(), before);
        assert_eq!(engine.expressions().count(), 2);
        assert_eq!(geometry.layer_info(id, &engine).unwrap().end, "2");

        assert!(
            geometry
                .set_layer(id + 1, Layer::new("0", "1"), &mut engine)
                .is_none()
        );
        assert_eq!(engine.expressions().count(), 2);

        geometry.remove_layer(id, &mut engine).unwrap();
        assert_eq!(engine.expressions().count(), 0);
        assert!(geometry.remove_layer(id, &mut engine).is_none());
    }

    #[test]
    fn replacing_layers_deletes_old_layer_expressions() {
        let mut engine = Engine::default();
        let (unrelated, _) = engine.create_expression("5");
        let mut geometry = CompiledGeometry1D::new();

        geometry.replace([Layer::new("0", "1"), Layer::new("1", "2")], &mut engine);
        assert_eq!(engine.expressions().count(), 5);

        let changes = geometry.replace([Layer::new("0", "w")], &mut engine);
        assert_eq!(engine.expressions().count(), 3);
        assert_eq!(changes.deleted_expressions().len(), 4);
        assert_eq!(changes.created_expressions().len(), 2);
        assert!(engine.expression(unrelated).is_some());

        assert_eq!(
            geometry.layer_infos(&engine),
            [LayerInfo {
                id: 0,
                start: "0".into(),
                end: "w".into(),
            }]
        );
    }
}
