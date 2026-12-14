use crate::{
    data::{
        field::{ExprField, ExprInfo, FieldError, FieldSpec, Quantity},
        siv::StableIndexVector,
        units::Interval,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine, ExpressionValue},
    },
};
use serde::{Deserialize, Serialize};

pub const LAYER_START: FieldSpec = FieldSpec::constant("start", Quantity::Length);
pub const LAYER_END: FieldSpec = FieldSpec::constant("end", Quantity::Length);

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

    /// Checks both bounds before anything is changed, so layer edits are
    /// atomic.
    fn check(&self) -> Result<(), FieldError> {
        LAYER_START.check(&self.start)?;
        LAYER_END.check(&self.end)
    }
}

/// A layer as clients see it: its id and its bounds with their values.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct LayerInfo {
    pub id: usize,
    pub start: ExprInfo,
    pub end: ExprInfo,
}

/// 1D geometry bound to an [`Engine`]: each layer bound is an expression field
/// owned by this geometry.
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
    pub fn add_layer(
        &mut self,
        layer: Layer,
        engine: &mut Engine,
    ) -> Result<(usize, ChangeSet), FieldError> {
        let (layer, changes) = CompiledLayer::create(layer, engine)?;
        Ok((self.layers.push(layer), changes))
    }

    /// Replaces a layer's bounds in place, keeping its expression ids. Returns
    /// `None` when the layer does not exist.
    pub fn set_layer(
        &mut self,
        id: usize,
        layer: Layer,
        engine: &mut Engine,
    ) -> Option<Result<ChangeSet, FieldError>> {
        let interval = *self.layers.get(id)?.interval();
        Some(layer.check().map(|()| {
            let mut changes = interval
                .start
                .set(&LAYER_START, layer.start, engine)
                .expect("checked");
            changes.merge(
                interval
                    .end
                    .set(&LAYER_END, layer.end, engine)
                    .expect("checked"),
            );
            changes
        }))
    }

    /// Removes a layer and its expressions. Returns `None` when the layer does
    /// not exist.
    pub fn remove_layer(&mut self, id: usize, engine: &mut Engine) -> Option<ChangeSet> {
        let layer = self.layers.try_remove(id)?;
        Some(layer.delete(engine))
    }

    /// Replaces all layers, deleting the expressions of the old ones. The new
    /// layers get ids in iteration order, starting from 0. Nothing changes if
    /// any layer is rejected.
    pub fn replace(
        &mut self,
        layers: Vec<Layer>,
        engine: &mut Engine,
    ) -> Result<ChangeSet, FieldError> {
        for layer in &layers {
            layer.check()?;
        }

        let mut changes = ChangeSet::default();
        for (_, layer) in std::mem::take(&mut self.layers) {
            changes.merge(layer.delete(engine));
        }

        for layer in layers {
            let (layer, created) = CompiledLayer::create(layer, engine).expect("checked");
            changes.merge(created);
            self.layers.push(layer);
        }

        Ok(changes)
    }

    /// All layers with their current bounds, in id order.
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

    /// Every expression the layers own.
    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.layers.iter_values().flat_map(|layer| {
            [
                layer.interval.start.expression_id(),
                layer.interval.end.expression_id(),
            ]
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CompiledLayer {
    interval: Interval<ExprField>,
}

impl CompiledLayer {
    pub fn interval(&self) -> &Interval<ExprField> {
        &self.interval
    }

    /// Both bounds with the field rules applied.
    pub fn values(&self, engine: &Engine) -> Interval<ExpressionValue> {
        Interval::new(
            self.interval.start.value(&LAYER_START, engine),
            self.interval.end.value(&LAYER_END, engine),
        )
    }

    fn create(layer: Layer, engine: &mut Engine) -> Result<(Self, ChangeSet), FieldError> {
        layer.check()?;
        let (start, mut changes) =
            ExprField::create(&LAYER_START, layer.start, engine).expect("checked");
        let (end, end_changes) = ExprField::create(&LAYER_END, layer.end, engine).expect("checked");
        changes.merge(end_changes);
        Ok((
            Self {
                interval: Interval { start, end },
            },
            changes,
        ))
    }

    fn delete(self, engine: &mut Engine) -> ChangeSet {
        let mut changes = self.interval.start.delete(engine);
        changes.merge(self.interval.end.delete(engine));
        changes
    }

    fn info(&self, id: usize, engine: &Engine) -> LayerInfo {
        LayerInfo {
            id,
            start: self.interval.start.info(&LAYER_START, engine),
            end: self.interval.end.info(&LAYER_END, engine),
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

        let (id, _) = geometry
            .add_layer(Layer::new("0", "1"), &mut engine)
            .unwrap();
        let before = *geometry.layers().get(id).unwrap().interval();
        assert_eq!(engine.expressions().count(), 2);

        geometry
            .set_layer(id, Layer::new("0", "2"), &mut engine)
            .unwrap()
            .unwrap();
        assert_eq!(*geometry.layers().get(id).unwrap().interval(), before);
        assert_eq!(engine.expressions().count(), 2);
        assert_eq!(
            geometry.layer_info(id, &engine).unwrap().end.expression,
            "2"
        );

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

        geometry
            .replace(
                vec![Layer::new("0", "1"), Layer::new("1", "2")],
                &mut engine,
            )
            .unwrap();
        assert_eq!(engine.expressions().count(), 5);

        let changes = geometry
            .replace(vec![Layer::new("0", "w")], &mut engine)
            .unwrap();
        engine.evaluate_pending();
        assert_eq!(engine.expressions().count(), 3);
        assert_eq!(changes.deleted_expressions().len(), 4);
        assert_eq!(changes.created_expressions().len(), 2);
        assert!(engine.expression(unrelated).is_some());

        let layers = geometry.layer_infos(&engine);
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].id, 0);
        assert_eq!(layers[0].start.value.constant(), Some(0.0));
        assert_eq!(layers[0].end.expression, "w");
    }

    #[test]
    fn layer_bounds_must_be_constant_and_rejected_edits_change_nothing() {
        let mut engine = Engine::default();
        let mut geometry = CompiledGeometry1D::new();
        let (id, _) = geometry
            .add_layer(Layer::new("0", "1"), &mut engine)
            .unwrap();

        assert!(
            geometry
                .add_layer(Layer::new("0", "$x"), &mut engine)
                .is_err()
        );
        let error = geometry
            .set_layer(id, Layer::new("5", "1 + $t"), &mut engine)
            .unwrap()
            .unwrap_err();
        assert_eq!(error.field, "end");
        assert_eq!(
            geometry.layer_info(id, &engine).unwrap().start.expression,
            "0"
        );

        assert!(
            geometry
                .replace(
                    vec![Layer::new("0", "1"), Layer::new("$z", "2")],
                    &mut engine
                )
                .is_err()
        );
        assert_eq!(geometry.layers().len(), 1);
        assert_eq!(engine.expressions().count(), 2);
    }
}
