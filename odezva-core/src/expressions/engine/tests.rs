use super::*;
use crate::expressions::{
    CopyIndex,
    ast::{BinOpKind, MathFunction},
    runtime::{ExpressionRuntime, RuntimeBuildError, RuntimeBuildErrorKind},
};

fn create_parameter(engine: &mut Engine, name: &str, source: &str) -> (ParameterId, ExpressionId) {
    let (parameter_id, _) = engine
        .create_parameter(name, String::new(), source)
        .unwrap();
    let expression_id = engine.parameter(parameter_id).unwrap().expression_id();
    (parameter_id, expression_id)
}

fn deepest_reference(name: &str, depth: usize) -> String {
    let mut source = "1 ^ ".repeat(depth.saturating_sub(1));
    source.push_str(name);
    source
}

#[test]
fn serde_round_trip_rebuilds_sources_bindings_and_stable_ids() {
    let mut engine = Engine::default();
    let width_id = engine
        .create_parameter("width", "model width", "2 + $x")
        .unwrap()
        .0;
    let width_expression_id = engine.parameter(width_id).unwrap().expression_id();
    let (area_expression_id, _) = engine.create_expression("width ^ 2");
    engine.set_variable(VarKind::X, 3.0).unwrap();

    let json = serde_json::to_string(&engine).unwrap();
    let mut restored: Engine = serde_json::from_str(&json).unwrap();

    let width = restored.parameter(width_id).unwrap();
    assert_eq!(width.name(), "width");
    assert_eq!(width.description(), "model width");
    assert_eq!(width.expression_id(), width_expression_id);
    assert_eq!(
        restored.expression(area_expression_id).unwrap().source(),
        "width ^ 2"
    );
    assert_eq!(restored.variables().x, 3.0);
    assert_eq!(
        restored
            .expression(area_expression_id)
            .unwrap()
            .evaluation(),
        Some(Ok(25.0))
    );
    assert_eq!(restored.eval(area_expression_id).unwrap(), 25.0);

    let (next_expression_id, _) = restored.create_expression("0");
    assert!(next_expression_id > area_expression_id);
}

#[test]
fn exposes_parameters_expressions_and_cached_evaluations() {
    let mut engine = Engine::default();
    let (parameter_id, expression_id) = create_parameter(&mut engine, "width", "2 + 3");

    let parameter = engine.parameter(parameter_id).unwrap();
    assert_eq!(parameter.name(), "width");
    assert_eq!(parameter.description(), "");
    assert_eq!(parameter.expression_id(), expression_id);
    assert_eq!(engine.parameter_id("width"), Some(parameter_id));

    let expression = engine.expression(expression_id).unwrap();
    assert_eq!(expression.source(), "2 + 3");
    assert_eq!(expression.parameter_id(), Some(parameter_id));
    assert!(expression.parsed().is_ok());
    assert!(expression.evaluation().is_none());

    assert_eq!(engine.eval_parameter(parameter_id).unwrap(), 5.0);
    assert_eq!(
        engine.expression(expression_id).unwrap().evaluation(),
        Some(Ok(5.0))
    );
}

#[test]
fn exposes_combined_parameter_views_in_stable_id_order() {
    let mut engine = Engine::default();
    let (first, first_expression) = create_parameter(&mut engine, "first", "2 + 3");
    let (second, second_expression) = create_parameter(&mut engine, "second", "missing + 1");
    engine
        .set_parameter_description(first, "first description")
        .unwrap();
    engine.eval_parameter(first).unwrap();

    let first_view = engine.parameter_view(first).unwrap();
    assert_eq!(first_view.id, first);
    assert_eq!(first_view.name, "first");
    assert_eq!(first_view.description, "first description");
    assert_eq!(first_view.expression_id, first_expression);
    assert_eq!(first_view.expression_source, "2 + 3");
    assert!(matches!(first_view.status, ExpressionStatus::Value(5.0)));

    let views = engine.parameter_views();
    assert_eq!(
        views.iter().map(|view| view.id).collect::<Vec<_>>(),
        [first, second]
    );
    assert_eq!(views[1].expression_id, second_expression);
    assert!(matches!(
        &views[1].status,
        ExpressionStatus::UnresolvedParameters(names) if names == &["missing"]
    ));
}

#[test]
fn fetches_expression_views_in_requested_order_and_reports_missing_ids() {
    let mut engine = Engine::default();
    let (first, _) = engine.create_expression("1 + 2");
    let (second, _) = engine.create_expression("$x + 1");
    engine.eval(first).unwrap();

    let view = engine.expression_view(first).unwrap();
    assert_eq!(view.id, first);
    assert_eq!(view.source, "1 + 2");
    assert_eq!(view.parameter_id, None);
    assert!(matches!(view.status, ExpressionStatus::Value(3.0)));

    let views = engine.expression_views([second, first, second]).unwrap();
    assert_eq!(
        views.iter().map(|view| view.id).collect::<Vec<_>>(),
        [second, first, second]
    );
    assert!(matches!(&views[0].status, ExpressionStatus::Unevaluated));

    let missing = ExpressionId(usize::MAX);
    assert!(matches!(
        engine.expression_views([first, missing]),
        Err(ExpressionLookupError { expression_id }) if expression_id == missing
    ));
}

#[test]
fn expression_status_unifies_editing_and_evaluation_state() {
    let mut engine = Engine::default();
    let (invalid, _) = engine.create_expression("(1");
    assert!(matches!(
        engine.expression(invalid).unwrap().status(),
        ExpressionStatus::SyntaxError(_)
    ));

    let (unresolved, _) = engine.create_expression("missing + 1");
    assert!(matches!(
        engine.expression(unresolved).unwrap().status(),
        ExpressionStatus::UnresolvedParameters(names) if names == ["missing"]
    ));

    let (value, _) = engine.create_expression("1 + 2");
    assert!(matches!(
        engine.expression(value).unwrap().status(),
        ExpressionStatus::Unevaluated
    ));
    engine.eval(value).unwrap();
    assert!(matches!(
        engine.expression(value).unwrap().status(),
        ExpressionStatus::Value(result) if result == 3.0
    ));

    let (cycle, cycle_expression) = create_parameter(&mut engine, "cycle", "cycle");
    assert!(engine.eval_parameter(cycle).is_err());
    assert!(matches!(
        engine.expression(cycle_expression).unwrap().status(),
        ExpressionStatus::CircularDependency(ids) if ids == [cycle, cycle]
    ));
}

#[test]
fn classifies_transitive_variable_and_parameter_dependencies() {
    let mut engine = Engine::default();
    let (base, base_expression) = create_parameter(&mut engine, "base", "2");
    let (temporal, temporal_expression) = create_parameter(&mut engine, "temporal", "base + $t");
    let (spatial, spatial_expression) =
        create_parameter(&mut engine, "spatial", "max($x, $z) + base");
    let (_combined, combined_expression) =
        create_parameter(&mut engine, "combined", "temporal + spatial + $y");

    let dependencies = engine.dependencies(base_expression).unwrap();
    assert_eq!(dependencies.class(), DependencyClass::Constant);
    assert!(dependencies.variables.is_constant());
    assert!(dependencies.parameters.is_empty());

    let dependencies = engine.dependencies(temporal_expression).unwrap();
    assert_eq!(dependencies.class(), DependencyClass::Time);
    assert_eq!(dependencies.parameters, vec![base]);
    assert_eq!(
        dependencies.variables,
        VariableDependencies {
            time: true,
            ..VariableDependencies::default()
        }
    );

    let dependencies = engine.dependencies(spatial_expression).unwrap();
    assert_eq!(dependencies.class(), DependencyClass::Space);
    assert_eq!(dependencies.parameters, vec![base]);
    assert_eq!(
        dependencies.variables,
        VariableDependencies {
            x: true,
            z: true,
            ..VariableDependencies::default()
        }
    );

    let dependencies = engine.dependencies(combined_expression).unwrap();
    assert_eq!(dependencies.class(), DependencyClass::SpaceTime);
    assert_eq!(dependencies.parameters, vec![base, temporal, spatial]);
    assert_eq!(
        dependencies.variables,
        VariableDependencies {
            time: true,
            x: true,
            y: true,
            z: true,
            ..VariableDependencies::NONE
        }
    );

    assert!(matches!(
        engine.expression(combined_expression).unwrap().status(),
        ExpressionStatus::Unevaluated
    ));
}

#[test]
fn dependency_analysis_deduplicates_diamonds() {
    let mut engine = Engine::default();
    let (a, _) = create_parameter(&mut engine, "a", "$x");
    let (b, _) = create_parameter(&mut engine, "b", "a + 1");
    let (c, _) = create_parameter(&mut engine, "c", "a + 2");
    let (_d, d_expression) = create_parameter(&mut engine, "d", "b + c");

    let dependencies = engine.dependencies(d_expression).unwrap();

    assert_eq!(dependencies.parameters, vec![a, b, c]);
    assert_eq!(dependencies.class(), DependencyClass::Space);
    assert!(dependencies.variables.x);
}

#[test]
fn dependency_analysis_reports_invalid_unresolved_and_cyclic_expressions() {
    let mut engine = Engine::default();
    let (invalid, _) = engine.create_expression("(1");
    assert!(matches!(
        engine.dependencies(invalid),
        Err(EngineError::Dependency(DependencyError::InvalidExpression))
    ));

    let (unresolved, _) = engine.create_expression("missing + other");
    assert!(matches!(
        engine.dependencies(unresolved),
        Err(EngineError::Dependency(
            DependencyError::UnresolvedParameters(names)
        )) if names == ["missing", "other"]
    ));

    let (a, a_expression) = create_parameter(&mut engine, "a", "b");
    let (b, _) = create_parameter(&mut engine, "b", "a");
    assert!(matches!(
        engine.dependencies(a_expression),
        Err(EngineError::Dependency(DependencyError::CircularDependency(cycle)))
            if cycle == [a, b, a]
    ));
}

#[test]
fn expands_nested_constant_parameters_and_simplifies_to_a_constant() {
    let mut engine = Engine::default();
    create_parameter(&mut engine, "base", "2 + 3");
    create_parameter(&mut engine, "squared", "pow(base, 2)");
    create_parameter(&mut engine, "length", "sqrt(squared) + 1");
    let (expression_id, _) = engine.create_expression("length * 2");

    let simplified = engine.simplified_expression(expression_id).unwrap();

    assert_eq!(simplified, AstNode::Atom(Atom::Const(12.0)));
    assert!(matches!(
        engine.expression(expression_id).unwrap().status(),
        ExpressionStatus::Unevaluated
    ));
}

#[test]
fn parameter_expansion_preserves_dynamic_variables_and_numerical_errors() {
    let mut engine = Engine::default();
    create_parameter(&mut engine, "offset", "2 + 3");
    create_parameter(&mut engine, "position", "offset + $x");
    let (dynamic, _) = engine.create_expression("position * 1");

    assert_eq!(
        engine
            .simplified_expression(dynamic)
            .unwrap()
            .normalized_text(),
        "5 + $x"
    );

    create_parameter(&mut engine, "invalid", "sqrt(-1)");
    let (invalid, _) = engine.create_expression("invalid + 1");
    assert!(matches!(
        engine.simplified_expression(invalid),
        Err(EngineError::Numerical(NumericalError::Function(
            MathFunction::Sqrt
        )))
    ));
}

#[test]
fn simplifies_constant_dependency_diamonds_before_they_expand() {
    let mut engine = Engine::default();
    let (_, mut expression_id) = create_parameter(&mut engine, "p0", "1");
    let mut previous_name = "p0".to_owned();

    for index in 1..=40 {
        let name = format!("p{index}");
        let source = format!("{previous_name} + {previous_name}");
        (_, expression_id) = create_parameter(&mut engine, &name, &source);
        previous_name = name;
    }

    assert_eq!(
        engine.simplified_expression(expression_id).unwrap(),
        AstNode::Atom(Atom::Const(2.0_f64.powi(40)))
    );
}

#[test]
fn rejects_excessive_dynamic_parameter_expansion() {
    let mut engine = Engine::default();
    let (_, mut expression_id) = create_parameter(&mut engine, "p0", "$x");
    let mut previous_name = "p0".to_owned();

    for index in 1..=20 {
        let name = format!("p{index}");
        let source = format!("{previous_name} + {previous_name}");
        (_, expression_id) = create_parameter(&mut engine, &name, &source);
        previous_name = name;
    }

    assert!(matches!(
        engine.simplified_expression(expression_id),
        Err(EngineError::Dependency(
            DependencyError::ComplexityLimitExceeded { limit }
        )) if limit == Engine::MAX_SIMPLIFIED_AST_NODES
    ));
}

#[test]
fn reevaluation_reports_only_actual_result_changes() {
    let mut engine = Engine::default();
    let (a, a_expression) = create_parameter(&mut engine, "a", "1");
    let (_b, b_expression) = create_parameter(&mut engine, "b", "a + 1");
    let _ = engine.evaluate_pending();

    engine.set_parameter_expression(a, "2").unwrap();
    let report = engine.evaluate_pending();

    assert_eq!(
        report
            .evaluations
            .iter()
            .map(|evaluation| evaluation.expression_id)
            .collect::<Vec<_>>(),
        vec![a_expression, b_expression]
    );
    assert_eq!(
        report.changes,
        vec![
            EvaluationChange {
                expression_id: a_expression,
                previous: Ok(1.0),
                current: Ok(2.0),
            },
            EvaluationChange {
                expression_id: b_expression,
                previous: Ok(2.0),
                current: Ok(3.0),
            },
        ]
    );

    engine.set_parameter_expression(a, "1 + 1").unwrap();
    let report = engine.evaluate_pending();
    assert!(report.changes.is_empty());
}

#[test]
fn reevaluation_reports_diagnostic_transitions() {
    let mut engine = Engine::default();
    let (expression_id, _) = engine.create_expression("future + 1");
    assert!(engine.evaluate_pending().evaluations[0].result.is_err());

    let _ = engine.create_parameter("future", "", "2").unwrap();
    let report = engine.evaluate_pending();

    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.changes[0].expression_id, expression_id);
    assert!(matches!(
        &report.changes[0].previous,
        Err(EvaluationError::UnresolvedParameters(names)) if names == &["future"]
    ));
    assert_eq!(report.changes[0].current, Ok(3.0));
}

#[test]
fn non_invalidating_changes_leave_nothing_pending() {
    let mut engine = Engine::default();
    let (parameter_id, _) = create_parameter(&mut engine, "value", "1");
    let _ = engine.evaluate_pending();

    let changes = engine
        .set_parameter_description(parameter_id, "description")
        .unwrap();
    assert!(!changes.is_empty());
    assert!(!engine.has_pending_evaluations());
    assert_eq!(engine.evaluate_pending(), EvaluationReport::default());

    let no_change = engine
        .set_parameter_description(parameter_id, "description")
        .unwrap();
    assert!(no_change.is_empty());
}

#[test]
fn accumulated_edits_report_net_changes_since_the_last_evaluation() {
    let mut engine = Engine::default();
    let (a, a_expression) = create_parameter(&mut engine, "a", "1");
    let (_b, b_expression) = create_parameter(&mut engine, "b", "a * 10");
    let _ = engine.evaluate_pending();

    let mut changes = engine.set_parameter_expression(a, "2").unwrap();
    // A direct evaluation in between must not hide the change from the report.
    assert_eq!(engine.eval(b_expression).unwrap(), 20.0);
    changes.merge(engine.set_parameter_expression(a, "3").unwrap());
    assert_eq!(
        changes.invalidated_expressions(),
        [a_expression, b_expression]
    );
    assert!(engine.has_pending_evaluations());

    let report = engine.evaluate_pending();
    assert_eq!(
        report.changes,
        vec![
            EvaluationChange {
                expression_id: a_expression,
                previous: Ok(1.0),
                current: Ok(3.0),
            },
            EvaluationChange {
                expression_id: b_expression,
                previous: Ok(10.0),
                current: Ok(30.0),
            },
        ]
    );
    assert!(!engine.has_pending_evaluations());

    engine.set_parameter_expression(a, "4").unwrap();
    engine.set_parameter_expression(a, "3").unwrap();
    let report = engine.evaluate_pending();
    assert_eq!(report.evaluations.len(), 2);
    assert!(report.changes.is_empty());
}

#[test]
fn merging_drops_entities_created_and_deleted_in_the_same_span() {
    let mut engine = Engine::default();
    let (kept, mut changes) = engine.create_expression("1");
    let (temporary, created) = engine.create_expression("2");
    changes.merge(created);
    changes.merge(engine.delete_expression(temporary).unwrap());

    assert_eq!(changes.created_expressions(), [kept]);
    assert!(changes.deleted_expressions().is_empty());
    assert_eq!(changes.invalidated_expressions(), [kept]);

    let report = engine.evaluate_pending();
    assert_eq!(report.evaluations.len(), 1);
    assert_eq!(report.evaluations[0].expression_id, kept);
}

#[test]
fn varying_status_reports_transitive_variables_with_a_preview_value() {
    let mut engine = Engine::default();
    let (_base, base_expression) = create_parameter(&mut engine, "base", "2");
    let (_eps, eps_expression) = create_parameter(&mut engine, "eps", "base + $t");
    let (scaled, _) = engine.create_expression("eps * 2 + $x");
    let _ = engine.evaluate_pending();

    assert!(matches!(
        engine.expression(base_expression).unwrap().status(),
        ExpressionStatus::Value(2.0)
    ));
    assert!(matches!(
        engine.expression(eps_expression).unwrap().status(),
        ExpressionStatus::Varying {
            preview: 2.0,
            variables: VariableDependencies {
                time: true,
                x: false,
                y: false,
                z: false,
                ..
            },
        }
    ));
    assert!(matches!(
        engine.expression(scaled).unwrap().status(),
        ExpressionStatus::Varying {
            preview: 4.0,
            variables: VariableDependencies {
                time: true,
                x: true,
                y: false,
                z: false,
                ..
            },
        }
    ));
}

#[test]
fn deserialization_rejects_inconsistent_stored_engines() {
    let load = |json: &str| serde_json::from_str::<Engine>(json).map_err(|e| e.to_string());
    let variables = r#""variables":{"t":0.0,"x":0.0,"y":0.0,"z":0.0}"#;

    let cases = [
        (
            r#"{"next_expr_id":2,"next_param_id":0,"expressions":[{"id":0,"source":"1","parameter":null},{"id":0,"source":"2","parameter":null}],"parameters":[],"#,
            "duplicate expression id 0",
        ),
        (
            r#"{"next_expr_id":1,"next_param_id":1,"expressions":[],"parameters":[{"id":0,"name":"a","description":"","expression_id":0}],"#,
            "missing expression 0",
        ),
        (
            r#"{"next_expr_id":1,"next_param_id":1,"expressions":[{"id":0,"source":"1","parameter":null}],"parameters":[{"id":0,"name":"a","description":"","expression_id":0}],"#,
            "not owned by parameter 0",
        ),
        (
            r#"{"next_expr_id":1,"next_param_id":0,"expressions":[{"id":0,"source":"1","parameter":3}],"parameters":[],"#,
            "claims missing parameter 3",
        ),
        (
            r#"{"next_expr_id":2,"next_param_id":2,"expressions":[{"id":0,"source":"1","parameter":0},{"id":1,"source":"2","parameter":1}],"parameters":[{"id":0,"name":"a","description":"","expression_id":0},{"id":1,"name":"a","description":"","expression_id":1}],"#,
            "name already exists",
        ),
        (
            r#"{"next_expr_id":1,"next_param_id":1,"expressions":[{"id":0,"source":"1","parameter":0}],"parameters":[{"id":0,"name":"PI","description":"","expression_id":0}],"#,
            "name is reserved",
        ),
    ];

    for (prefix, expected) in cases {
        let error = load(&format!("{prefix}{variables}}}")).unwrap_err();
        assert!(
            error.contains(expected),
            "`{error}` should mention `{expected}`"
        );
    }

    let error = load(
        r#"{"next_expr_id":0,"next_param_id":0,"expressions":[],"parameters":[],"variables":{"t":0.0,"x":1e999,"y":0.0,"z":0.0}}"#,
    );
    assert!(error.is_err());
}

#[test]
fn new_ids_fill_the_gaps_below_stored_ids() {
    let json = r#"{"next_expr_id":0,"next_param_id":0,"expressions":[{"id":4,"source":"1","parameter":2}],"parameters":[{"id":2,"name":"a","description":"","expression_id":4}],"variables":{"t":0.0,"x":0.0,"y":0.0,"z":0.0}}"#;
    let mut engine: Engine = serde_json::from_str(json).unwrap();

    let (expression_id, _) = engine.create_expression("a");
    assert_eq!(expression_id, ExpressionId(0));
    let (parameter_id, _) = engine.create_parameter("b", "", "1").unwrap();
    assert_eq!(parameter_id, ParameterId(0));
    assert_eq!(engine.eval(expression_id).unwrap(), 1.0);
    let (next, _) = engine.create_expression("2");
    assert_eq!(next, ExpressionId(2));
    // Counters saved stay past every id in use.
    let saved = serde_json::to_value(&engine).unwrap();
    assert_eq!(saved["next_expr_id"], 5);
    assert_eq!(saved["next_param_id"], 3);
}

#[test]
fn expression_edit_invalidates_all_transitive_dependants() {
    let mut engine = Engine::default();
    let (a, a_expression) = create_parameter(&mut engine, "a", "1");
    let (b, b_expression) = create_parameter(&mut engine, "b", "a + 1");
    let (c, c_expression) = create_parameter(&mut engine, "c", "b + 1");
    let (_unrelated, unrelated_expression) = create_parameter(&mut engine, "d", "10");
    let _ = engine.evaluate_pending();

    let changes = engine.set_parameter_expression(a, "4").unwrap();

    assert_eq!(changes.updated_expressions(), [a_expression]);
    assert_eq!(
        changes.invalidated_expressions(),
        vec![a_expression, b_expression, c_expression]
    );
    assert_eq!(changes.invalidated_parameters(), [a, b, c]);
    assert!(
        engine
            .expression(unrelated_expression)
            .unwrap()
            .evaluation()
            .is_some()
    );
    assert_eq!(engine.eval_parameter(c).unwrap(), 6.0);
}

#[test]
fn invalidation_deduplicates_diamond_dependencies() {
    let mut engine = Engine::default();
    let (a, a_expression) = create_parameter(&mut engine, "a", "1");
    let (b, b_expression) = create_parameter(&mut engine, "b", "a + 1");
    let (c, c_expression) = create_parameter(&mut engine, "c", "a + 2");
    let (d, d_expression) = create_parameter(&mut engine, "d", "b + c");

    let changes = engine.set_parameter_expression(a, "2").unwrap();

    assert_eq!(
        changes.invalidated_expressions(),
        vec![a_expression, b_expression, c_expression, d_expression]
    );
    assert_eq!(changes.invalidated_parameters(), [a, b, c, d]);
}

#[test]
fn invalidation_traverses_a_long_chain_in_dependency_order() {
    const CHAIN_LENGTH: usize = 512;

    let mut engine = Engine::default();
    let (root, root_expression) = create_parameter(&mut engine, "p0", "1");
    let mut parameter_ids = vec![root];
    let mut expression_ids = vec![root_expression];
    let mut previous_name = "p0".to_owned();

    for index in 1..CHAIN_LENGTH {
        let name = format!("p{index}");
        let (parameter_id, expression_id) = create_parameter(&mut engine, &name, &previous_name);
        parameter_ids.push(parameter_id);
        expression_ids.push(expression_id);
        previous_name = name;
    }

    let changes = engine.set_parameter_expression(root, "2").unwrap();

    assert_eq!(changes.invalidated_expressions(), expression_ids);
    assert_eq!(changes.invalidated_parameters(), parameter_ids);
}

#[test]
fn creating_parameter_resolves_and_invalidates_existing_references() {
    let mut engine = Engine::default();
    let (expression_id, _) = engine.create_expression("future + 1");

    assert!(matches!(
        engine.eval(expression_id),
        Err(EngineError::Evaluation(
            EvaluationError::UnresolvedParameters(names)
        )) if names == ["future"]
    ));

    let (parameter_id, changes) = engine
        .create_parameter("future", String::new(), "2")
        .unwrap();
    let parameter_expression = engine.parameter(parameter_id).unwrap().expression_id();

    assert_eq!(changes.created_parameters(), [parameter_id]);
    assert_eq!(changes.created_expressions(), [parameter_expression]);
    assert_eq!(
        changes.invalidated_expressions(),
        vec![expression_id, parameter_expression]
    );
    assert_eq!(engine.eval(expression_id).unwrap(), 3.0);
    assert_eq!(
        engine
            .expression(expression_id)
            .unwrap()
            .parsed()
            .unwrap()
            .references()[0]
            .target,
        Some(parameter_id)
    );
}

#[test]
fn deleting_parameter_makes_dependants_unresolved() {
    let mut engine = Engine::default();
    let (a, a_expression) = create_parameter(&mut engine, "a", "2");
    let (b, b_expression) = create_parameter(&mut engine, "b", "a + 1");
    assert_eq!(engine.eval_parameter(b).unwrap(), 3.0);

    let changes = engine.delete_parameter(a).unwrap();

    assert_eq!(changes.deleted_parameters(), [a]);
    assert_eq!(changes.deleted_expressions(), [a_expression]);
    assert_eq!(changes.invalidated_parameters(), [b]);
    assert_eq!(changes.invalidated_expressions(), [b_expression]);
    assert!(matches!(
        engine.eval_parameter(b),
        Err(EngineError::Evaluation(
            EvaluationError::UnresolvedParameters(names)
        )) if names == ["a"]
    ));
}

#[test]
fn renaming_parameter_rewrites_only_resolved_references() {
    let mut engine = Engine::default();
    let (a, _) = create_parameter(&mut engine, "a", "2");
    let (b, b_expression) = create_parameter(&mut engine, "b", "a + a * a");
    let (unresolved_expression, _) = engine.create_expression("other + 1");
    assert_eq!(engine.eval_parameter(b).unwrap(), 6.0);

    let changes = engine.set_parameter_name(a, "length").unwrap();

    assert_eq!(changes.updated_parameters(), [a]);
    assert_eq!(changes.updated_expressions(), [b_expression]);
    assert_eq!(engine.parameter(a).unwrap().name(), "length");
    assert_eq!(
        engine.expression(b_expression).unwrap().source(),
        "length + length * length"
    );
    assert_eq!(
        engine.expression(unresolved_expression).unwrap().source(),
        "other + 1"
    );
    assert_eq!(engine.eval_parameter(b).unwrap(), 6.0);
}

#[test]
fn rename_can_resolve_references_to_the_new_name() {
    let mut engine = Engine::default();
    let (parameter_id, _) = create_parameter(&mut engine, "old", "4");
    let (expression_id, _) = engine.create_expression("new + 1");
    assert!(engine.eval(expression_id).is_err());

    let changes = engine.set_parameter_name(parameter_id, "new").unwrap();

    assert!(changes.invalidated_expressions().contains(&expression_id));
    assert_eq!(engine.eval(expression_id).unwrap(), 5.0);
}

#[test]
fn description_edit_does_not_invalidate_evaluations() {
    let mut engine = Engine::default();
    let (parameter_id, expression_id) = create_parameter(&mut engine, "a", "2");
    assert_eq!(engine.eval_parameter(parameter_id).unwrap(), 2.0);

    let changes = engine
        .set_parameter_description(parameter_id, "A useful value")
        .unwrap();

    assert_eq!(changes.updated_parameters(), [parameter_id]);
    assert!(changes.invalidated_expressions().is_empty());
    assert_eq!(
        engine.expression(expression_id).unwrap().evaluation(),
        Some(Ok(2.0))
    );
    assert!(
        engine
            .set_parameter_description(parameter_id, "A useful value")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn variable_change_invalidates_only_its_transitive_dependants() {
    let mut engine = Engine::default();
    let (x_parameter, x_expression) = create_parameter(&mut engine, "from_x", "$x + 1");
    let (dependent, dependent_expression) =
        create_parameter(&mut engine, "dependent", "from_x * 2");
    let (_y_parameter, y_expression) = create_parameter(&mut engine, "from_y", "$y + 1");
    let _ = engine.evaluate_pending();

    let changes = engine.set_variable(VarKind::X, 3.0).unwrap();

    assert_eq!(
        changes.invalidated_expressions(),
        vec![x_expression, dependent_expression]
    );
    assert_eq!(
        changes.invalidated_parameters(),
        vec![x_parameter, dependent]
    );
    assert!(
        engine
            .expression(y_expression)
            .unwrap()
            .evaluation()
            .is_some()
    );
    assert_eq!(engine.eval_parameter(dependent).unwrap(), 8.0);
    assert!(engine.set_variable(VarKind::X, 3.0).unwrap().is_empty());
}

#[test]
fn rejects_non_finite_variable_values_without_changing_state() {
    let mut engine = Engine::default();
    let (expression_id, _) = engine.create_expression("$x");
    engine.set_variable(VarKind::X, 1.0).unwrap();
    assert_eq!(engine.eval(expression_id).unwrap(), 1.0);

    for value in [Real::NAN, Real::INFINITY, Real::NEG_INFINITY] {
        assert!(matches!(
            engine.set_variable(VarKind::X, value),
            Err(EngineError::NonFiniteVariable(VarKind::X))
        ));
    }

    assert_eq!(engine.variables().x, 1.0);
    assert_eq!(
        engine.expression(expression_id).unwrap().evaluation(),
        Some(Ok(1.0))
    );
}

#[test]
fn reports_non_finite_operation_and_function_results() {
    let mut engine = Engine::default();

    for (source, expected) in [
        ("1 / 0", NumericalError::DivisionByZero),
        ("1e308 * 1e308", NumericalError::Operator(BinOpKind::Mul)),
        ("0 ^ -1", NumericalError::DivisionByZero),
        ("sqrt(-1)", NumericalError::Function(MathFunction::Sqrt)),
        ("ln(0)", NumericalError::Function(MathFunction::Ln)),
        ("pow(-1, 0.5)", NumericalError::Operator(BinOpKind::Pow)),
    ] {
        let (expression_id, _) = engine.create_expression(source);
        assert!(matches!(
            engine.eval(expression_id),
            Err(EngineError::Evaluation(EvaluationError::Numerical(error)))
                if error == expected
        ));
        assert!(matches!(
            engine.expression(expression_id).unwrap().status(),
            ExpressionStatus::NumericalError(error) if *error == expected
        ));
    }

    let (underflow, _) = engine.create_expression("1e-999");
    assert_eq!(engine.eval(underflow).unwrap(), 0.0);
}

#[test]
fn reevaluation_reports_transition_to_numerical_error() {
    let mut engine = Engine::default();
    let (expression_id, _) = engine.create_expression("1");
    assert_eq!(engine.evaluate_pending().evaluations[0].result, Ok(1.0));

    engine.set_expression(expression_id, "1 / 0").unwrap();
    let report = engine.evaluate_pending();

    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.changes[0].previous, Ok(1.0));
    assert_eq!(
        report.changes[0].current,
        Err(EvaluationError::Numerical(NumericalError::DivisionByZero))
    );
}

#[test]
fn reports_self_and_multi_parameter_cycles() {
    let mut engine = Engine::default();
    let (a, _) = create_parameter(&mut engine, "a", "a + 1");

    assert!(matches!(
        engine.eval_parameter(a),
        Err(EngineError::Evaluation(EvaluationError::CircularDependency(cycle)))
            if cycle == [a, a]
    ));

    let mut engine = Engine::default();
    let (a, _) = create_parameter(&mut engine, "a", "b + 1");
    let (b, _) = create_parameter(&mut engine, "b", "a + 1");

    assert!(matches!(
        engine.eval_parameter(a),
        Err(EngineError::Evaluation(EvaluationError::CircularDependency(cycle)))
            if cycle == [a, b, a]
    ));
}

#[test]
fn evaluate_pending_caches_deterministic_cycle_diagnostics() {
    let mut engine = Engine::default();
    let (a, a_expression) = create_parameter(&mut engine, "a", "b");
    let (b, b_expression) = create_parameter(&mut engine, "b", "a");

    let _ = engine.evaluate_pending();

    for expression_id in [a_expression, b_expression] {
        assert!(matches!(
            engine.expression(expression_id).unwrap().evaluation(),
            Some(Err(EvaluationError::CircularDependency(cycle)))
                if cycle.as_slice() == [a, b, a]
        ));
    }
}

#[test]
fn bounds_parameter_depth_without_poisoning_shallower_evaluations() {
    let mut engine = Engine::default();
    let (first, mut expression_id) = create_parameter(&mut engine, "p0", "1");
    let mut parameter_ids = vec![first];
    let mut previous_name = "p0".to_owned();

    for index in 1..=Engine::MAX_PARAMETER_DEPTH {
        let name = format!("p{index}");
        let (parameter_id, next_expression_id) =
            create_parameter(&mut engine, &name, &previous_name);
        parameter_ids.push(parameter_id);
        expression_id = next_expression_id;
        previous_name = name;
    }

    assert!(matches!(
        engine.dependencies(expression_id),
        Err(EngineError::Dependency(
            DependencyError::ParameterDepthExceeded { limit }
        )) if limit == Engine::MAX_PARAMETER_DEPTH
    ));

    let deepest = *parameter_ids.last().unwrap();
    assert!(matches!(
        engine.eval_parameter(deepest),
        Err(EngineError::Evaluation(
            EvaluationError::ParameterDepthExceeded { limit }
        )) if limit == Engine::MAX_PARAMETER_DEPTH
    ));
    assert!(matches!(
        engine.expression(expression_id).unwrap().status(),
        ExpressionStatus::Unevaluated
    ));

    assert_eq!(
        engine
            .eval_parameter(parameter_ids[Engine::MAX_PARAMETER_DEPTH - 1])
            .unwrap(),
        1.0
    );
}

#[test]
fn evaluate_pending_publishes_uncached_contextual_depth_errors() {
    let mut engine = Engine::default();
    let deepest_name = format!("p{}", Engine::MAX_PARAMETER_DEPTH);
    let (root_expression, _) = engine.create_expression(&deepest_name);
    let (first_parameter, _) = create_parameter(&mut engine, "p0", "1");
    let mut previous_name = String::from("p0");

    for index in 1..=Engine::MAX_PARAMETER_DEPTH {
        let name = format!("p{index}");
        create_parameter(&mut engine, &name, &previous_name);
        previous_name = name;
    }

    let evaluations = engine.evaluate_pending().evaluations;
    assert!(
        evaluations
            .windows(2)
            .all(|pair| pair[0].expression_id < pair[1].expression_id)
    );
    assert!(matches!(
        &evaluations[0],
        ExpressionEvaluation {
            expression_id,
            result: Err(
                EvaluationError::ParameterDepthExceeded { .. }
                    | EvaluationError::ComposedDepthExceeded { .. }
            ),
        } if *expression_id == root_expression
    ));
    assert!(matches!(
        engine.expression(root_expression).unwrap().status(),
        ExpressionStatus::Unevaluated
    ));

    engine
        .set_parameter_expression(first_parameter, "2")
        .unwrap();
    let report = engine.evaluate_pending();
    assert!(matches!(
        &report.evaluations[0],
        ExpressionEvaluation {
            expression_id,
            result: Err(
                EvaluationError::ParameterDepthExceeded { .. }
                    | EvaluationError::ComposedDepthExceeded { .. }
            ),
        } if *expression_id == root_expression
    ));
    assert!(matches!(
        engine.expression(root_expression).unwrap().status(),
        ExpressionStatus::Unevaluated
    ));
}

#[test]
fn accepts_ordinary_max_depth_ast_evaluation_and_expansion() {
    let mut engine = Engine::default();
    let source = deepest_reference("1", Engine::MAX_COMPOSED_DEPTH);
    let (expression_id, _) = engine.create_expression(source);

    assert_eq!(engine.eval(expression_id).unwrap(), 1.0);
    assert_eq!(
        engine.simplified_expression(expression_id).unwrap(),
        AstNode::Atom(Atom::Const(1.0))
    );
}

#[test]
fn rejects_composed_ast_and_parameter_depth_without_poisoning_recovery() {
    let mut engine = Engine::default();
    let (leaf, _) = create_parameter(&mut engine, "leaf", "1");
    let source = deepest_reference("leaf", Engine::MAX_COMPOSED_DEPTH);
    let (deep, deep_expression) = create_parameter(&mut engine, "deep", &source);

    assert!(matches!(
        engine.eval_parameter(deep),
        Err(EngineError::Evaluation(
            EvaluationError::ComposedDepthExceeded { limit }
        )) if limit == Engine::MAX_COMPOSED_DEPTH
    ));
    assert!(
        engine
            .expression(deep_expression)
            .unwrap()
            .evaluation()
            .is_none()
    );

    for result in [
        engine.dependencies(deep_expression).map(|_| ()),
        engine.simplified_expression(deep_expression).map(|_| ()),
    ] {
        assert!(matches!(
            result,
            Err(EngineError::Dependency(
                DependencyError::ComposedDepthExceeded { limit }
            )) if limit == Engine::MAX_COMPOSED_DEPTH
        ));
    }

    let runtime_error = ExpressionRuntime::new(
        &engine,
        [deep_expression],
        std::iter::empty::<(Real, Real, Real)>(),
    )
    .unwrap_err();
    assert!(matches!(
        runtime_error,
        RuntimeBuildError::Expression {
            expression_id,
            source: RuntimeBuildErrorKind::Engine(EngineError::Dependency(
                DependencyError::ComposedDepthExceeded { limit }
            )),
        } if expression_id == deep_expression && limit == Engine::MAX_COMPOSED_DEPTH
    ));

    assert_eq!(engine.eval_parameter(leaf).unwrap(), 1.0);
    assert!(matches!(
        engine.eval_parameter(deep),
        Err(EngineError::Evaluation(
            EvaluationError::ComposedDepthExceeded { .. }
        ))
    ));

    engine.set_parameter_expression(deep, "leaf").unwrap();
    assert_eq!(engine.eval_parameter(deep).unwrap(), 1.0);
}

#[test]
fn invalid_source_is_preserved_for_editing() {
    let mut engine = Engine::default();
    let (expression_id, _) = engine.create_expression("(1 + 2");

    assert_eq!(engine.expression(expression_id).unwrap().source(), "(1 + 2");
    assert!(engine.expression(expression_id).unwrap().parsed().is_err());
    assert!(matches!(
        engine.eval(expression_id),
        Err(EngineError::Evaluation(EvaluationError::InvalidExpression))
    ));

    engine.set_expression(expression_id, "1 + 2").unwrap();
    assert_eq!(engine.eval(expression_id).unwrap(), 3.0);
}

#[test]
fn evaluates_functions_and_tracks_dependencies_inside_arguments() {
    let mut engine = Engine::default();
    let (scale, scale_expression) = create_parameter(&mut engine, "scale", "4");
    let (material, material_expression) = create_parameter(
        &mut engine,
        "material",
        "max(sqrt(scale), sin($x)) + pow(2, 3) + log(8, 2)",
    );
    engine
        .set_variable(VarKind::X, std::f64::consts::FRAC_PI_2)
        .unwrap();

    assert_eq!(engine.eval_parameter(material).unwrap(), 13.0);

    let changes = engine.set_variable(VarKind::X, 0.25).unwrap();
    assert_eq!(changes.invalidated_expressions(), vec![material_expression]);
    assert_eq!(changes.invalidated_parameters(), [material]);
    assert!(
        engine
            .expression(scale_expression)
            .unwrap()
            .evaluation()
            .is_some()
    );

    engine.set_parameter_name(scale, "base").unwrap();
    assert_eq!(
        engine.expression(material_expression).unwrap().source(),
        "max(sqrt(base), sin($x)) + pow(2, 3) + log(8, 2)"
    );
}

#[test]
fn evaluates_builtin_constants_and_reserves_their_names() {
    let mut engine = Engine::default();
    let (expression_id, _) = engine.create_expression("sin(PI / 2) + ln(E) + TAU");

    let value = engine.eval(expression_id).unwrap();
    assert!((value - (2.0 + std::f64::consts::TAU)).abs() < 1e-14);
    assert!(
        engine
            .expression(expression_id)
            .unwrap()
            .parsed()
            .unwrap()
            .references()
            .is_empty()
    );

    for (name, expected) in [
        ("C_0", 299_792_458.0),
        ("EPSILON_0", 8.854_187_818_8e-12),
        ("MU_0", 1.256_637_061_27e-6),
        ("Z_0", 376.730_313_412),
    ] {
        let (expression_id, _) = engine.create_expression(name);
        assert_eq!(engine.eval(expression_id).unwrap(), expected);
    }

    for name in ["PI", "TAU", "E", "C_0", "EPSILON_0", "MU_0", "Z_0"] {
        assert!(matches!(
            engine.create_parameter(name, "", "1"),
            Err(EngineError::ReservedName)
        ));
    }

    for name in ["pi", "tau", "e"] {
        assert!(engine.create_parameter(name, "", "1").is_ok());
    }
}

#[test]
fn owned_expressions_cannot_be_deleted_directly() {
    let mut engine = Engine::default();
    let (_, expression_id) = create_parameter(&mut engine, "a", "1");

    assert!(matches!(
        engine.delete_expression(expression_id),
        Err(EngineError::ExpressionOwnedByParameter)
    ));
}

#[test]
fn copy_indices_preview_copy_zero_and_evaluate_per_copy() {
    let mut engine = Engine::default();
    engine.create_parameter("pitch", "", "2 + $n").unwrap();
    let (graded, _) = engine.create_expression("pitch * $i");
    let (timed, _) = engine.create_expression("$t + $j");
    let (plain, _) = engine.create_expression("3");
    engine.evaluate_pending();

    let preview = engine.expression_value(graded).unwrap();
    assert!(matches!(
        preview,
        ExpressionValue::Varying { preview, variables }
            if preview == 0.0 && variables.i && variables.n && !variables.time
    ));
    let copy = CopyIndex {
        i: 3,
        j: 1,
        k: 0,
        n: 2,
        m: 0,
    };
    assert_eq!(
        engine.value_at(graded, copy),
        Some(ExpressionValue::Value { value: 12.0 })
    );
    assert!(matches!(
        engine.value_at(timed, copy),
        Some(ExpressionValue::Varying { preview, variables })
            if preview == 1.0 && variables == VariableDependencies::TIME
    ));
    assert_eq!(engine.value_at(plain, copy), engine.expression_value(plain));
}

fn rows(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(|cell| cell.to_string()).collect())
        .collect()
}

fn horn(engine: &mut Engine) -> TableId {
    engine
        .create_table(
            "horn",
            "",
            vec!["x".into(), "w".into()],
            rows(&[&["0", "1"], &["1", "w1"], &["2", "5"], &["4", "5"]]),
        )
        .unwrap()
        .0
}

#[test]
fn interp_and_spline_read_a_tables_columns() {
    let mut engine = Engine::default();
    let (w1, _) = create_parameter(&mut engine, "w1", "3");
    horn(&mut engine);
    let (linear, _) = engine.create_expression("interp(0.5, horn.x, horn.w)");
    let (smooth, _) = engine.create_expression("spline(1, horn.x, horn.w)");
    let (between, _) = engine.create_expression("spline(3, horn.x, horn.w)");
    let (inverse, _) = engine.create_expression("interp(4, horn.w, horn.x)");
    engine.evaluate_pending();

    assert_eq!(engine.eval(linear).unwrap(), 2.0);
    // A spline passes through its rows. Between 2 and 4 it rises a little
    // above 5: the slope at 2 carries the rise before it, (5 - 3) / (4 - 1).
    assert_eq!(engine.eval(smooth).unwrap(), 3.0);
    assert!((engine.eval(between).unwrap() - (5.0 + 1.0 / 6.0)).abs() < 1e-12);
    // `w` rises through 1, 3, 5, then stays: no key column.
    assert_eq!(
        engine.expression_value(inverse).unwrap(),
        ExpressionValue::Error {
            error: ExpressionErrorKind::Table,
            message: "the key column is not strictly rising or falling".into(),
        }
    );

    // A cell's parameter reaches the readers.
    engine.set_parameter_expression(w1, "2").unwrap();
    engine.evaluate_pending();
    assert_eq!(engine.eval(linear).unwrap(), 1.5);
    assert_eq!(engine.eval(smooth).unwrap(), 2.0);
}

#[test]
fn a_spline_is_catmull_rom_and_falling_keys_look_up() {
    let mut engine = Engine::default();
    engine
        .create_table(
            "t",
            "",
            vec!["k".into(), "v".into()],
            rows(&[&["3", "0"], &["2", "1"], &["1", "0"], &["0", "1"]]),
        )
        .unwrap();
    // Between keys 2 and 1 the slopes are (0 - 0) / (1 - 3) = 0 at both
    // ends, so halfway is the mean.
    let (half, _) = engine.create_expression("spline(1.5, t.k, t.v)");
    // Between 3 and 2: slope -1/1... one-sided at 3, (0 - 0)/(1 - 3) at 2.
    let (quarter, _) = engine.create_expression("spline(2.75, t.k, t.v)");
    let (outside, _) = engine.create_expression("interp(3.5, t.k, t.v)");
    engine.evaluate_pending();

    assert_eq!(engine.eval(half).unwrap(), 0.5);
    // h = -1, t = 0.25, m0 = (1 - 0) / (2 - 3) = -1, m1 = 0.
    let (t, h, m0) = (0.25_f64, -1.0, -1.0);
    let expected = (-2.0 * t.powi(3) + 3.0 * t * t) + (t.powi(3) - 2.0 * t * t + t) * h * m0;
    assert!((engine.eval(quarter).unwrap() - expected).abs() < 1e-12);
    assert_eq!(
        engine.expression_value(outside).unwrap(),
        ExpressionValue::Error {
            error: ExpressionErrorKind::OutsideTable,
            message: "the value is outside the key column's range".into(),
        }
    );
}

#[test]
fn tables_report_bad_names_cells_and_shapes() {
    let mut engine = Engine::default();
    horn(&mut engine);
    let (missing, _) = engine.create_expression("interp(1, horn.y, horn.w)");
    let (unknown, _) = engine.create_expression("interp(1, cone.x, cone.w)");
    engine.evaluate_pending();
    let message = |engine: &Engine, id| match engine.expression_value(id).unwrap() {
        ExpressionValue::Error {
            error: ExpressionErrorKind::Table,
            message,
        } => message,
        other => panic!("{other:?}"),
    };
    assert_eq!(message(&engine, missing), "table `horn` has no column `y`");
    assert_eq!(message(&engine, unknown), "there is no table `cone`");
    // `w1` is no parameter yet.
    let (cell, _) = engine.create_expression("interp(1, horn.x, horn.w)");
    engine.evaluate_pending();
    assert!(message(&engine, cell).starts_with("horn.w row 2: unresolved parameters"));

    // A cell may not vary.
    create_parameter(&mut engine, "w1", "2 + $t");
    engine.evaluate_pending();
    assert_eq!(
        message(&engine, cell),
        "horn.w row 2 varies; a table's cells must be constant"
    );

    // Names are shared with parameters; shapes are checked.
    assert!(matches!(
        engine.create_parameter("horn", "", "1"),
        Err(EngineError::NameAlreadyExists)
    ));
    assert!(matches!(
        engine.create_table("w1", "", vec!["a".into()], rows(&[&["1"], &["2"]])),
        Err(EngineError::NameAlreadyExists)
    ));
    for (columns, cells) in [
        (vec![], rows(&[&[], &[]])),
        (vec!["a".into()], rows(&[&["1"]])),
        (
            vec!["a".into(), "a".into()],
            rows(&[&["1", "2"], &["3", "4"]]),
        ),
        (vec!["1a".into()], rows(&[&["1"], &["2"]])),
        (vec!["a".into()], rows(&[&["1"], &["2", "3"]])),
    ] {
        assert!(matches!(
            engine.create_table("cone", "", columns, cells),
            Err(EngineError::TableShape(_))
        ));
    }
}

#[test]
fn renaming_a_table_or_column_rewrites_readers_and_delete_unresolves_them() {
    let mut engine = Engine::default();
    create_parameter(&mut engine, "w1", "3");
    let id = horn(&mut engine);
    let (reader, _) = engine.create_expression("2 * interp(1, horn.x, horn.w)");
    engine.evaluate_pending();
    assert_eq!(engine.references_to_table(id), vec![reader]);

    engine
        .update_table(
            id,
            TableEdit {
                name: Some("flare".into()),
                columns: Some(vec!["x".into(), "width".into()]),
                ..TableEdit::default()
            },
        )
        .unwrap();
    engine.evaluate_pending();
    assert_eq!(
        engine.expression(reader).unwrap().source(),
        "2 * interp(1, flare.x, flare.width)"
    );
    assert_eq!(engine.eval(reader).unwrap(), 6.0);

    // New rows replace the cells; the readers follow.
    engine
        .update_table(
            id,
            TableEdit {
                rows: Some(rows(&[&["0", "0"], &["2", "8"]])),
                ..TableEdit::default()
            },
        )
        .unwrap();
    engine.evaluate_pending();
    assert_eq!(engine.eval(reader).unwrap(), 8.0);

    // A round trip keeps the table.
    let json = serde_json::to_string(&engine).unwrap();
    let mut restored: Engine = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.eval(reader).unwrap(), 8.0);
    assert_eq!(restored.table(id).unwrap().name(), "flare");

    engine.delete_table(id).unwrap();
    engine.evaluate_pending();
    assert!(matches!(
        engine.expression_value(reader).unwrap(),
        ExpressionValue::Error {
            error: ExpressionErrorKind::Table,
            ..
        }
    ));
}

#[test]
fn a_lookup_varies_per_copy_and_runs_in_a_runtime() {
    let mut engine = Engine::default();
    create_parameter(&mut engine, "w1", "3");
    horn(&mut engine);
    let (per_copy, _) = engine.create_expression("interp($i, horn.x, horn.w)");
    let (in_space, _) = engine.create_expression("spline($x, horn.x, horn.w) * 2");
    engine.evaluate_pending();
    assert_eq!(
        engine.value_at(
            per_copy,
            CopyIndex {
                i: 1,
                ..CopyIndex::ZERO
            }
        ),
        Some(ExpressionValue::Value { value: 3.0 })
    );

    let mut runtime = ExpressionRuntime::new(
        &engine,
        [in_space],
        [(0.5, 0.0, 0.0), (2.0, 0.0, 0.0), (9.0, 0.0, 0.0)],
    )
    .unwrap();
    // The last point is outside the table.
    assert!(runtime.evaluate_space().is_err());
    runtime
        .set_coordinates([(1.0, 0.0, 0.0), (2.0, 0.0, 0.0)])
        .unwrap();
    runtime.evaluate_space().unwrap();
    let mut values = [0.0; 2];
    runtime.fill_output(0, &mut values).unwrap();
    assert_eq!(values, [6.0, 10.0]);
}

#[test]
fn a_table_that_reads_itself_is_an_error_not_a_hang() {
    let mut engine = Engine::default();
    create_parameter(&mut engine, "w1", "interp(1, horn.x, horn.w)");
    horn(&mut engine);
    let (reader, _) = engine.create_expression("interp(1, horn.x, horn.w)");
    engine.evaluate_pending();
    assert!(matches!(
        engine.expression_value(reader).unwrap(),
        ExpressionValue::Error { .. }
    ));
}

#[test]
fn a_column_outside_a_lookup_does_not_parse() {
    let mut engine = Engine::default();
    let (id, _) = engine.create_expression("horn.x + 1");
    let (wrong, _) = engine.create_expression("interp(1, horn, horn.w)");
    assert!(matches!(
        engine.expression(id).unwrap().status(),
        ExpressionStatus::SyntaxError(_)
    ));
    assert!(matches!(
        engine.expression(wrong).unwrap().status(),
        ExpressionStatus::SyntaxError(_)
    ));
}
