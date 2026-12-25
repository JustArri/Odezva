use super::*;

fn parameter(engine: &mut Engine, name: &str, source: &str) -> ParameterId {
    engine.create_parameter(name, "", source).unwrap().0
}

#[test]
fn builds_dense_entries_and_remaps_shared_parameters() {
    let mut engine = Engine::default();
    let unused = parameter(&mut engine, "unused", "99");
    engine.delete_parameter(unused).unwrap();
    let base = parameter(&mut engine, "base", "2 + 3");
    let scaled = parameter(&mut engine, "scaled", "base * $x");
    let (output, _) = engine.create_expression("scaled + base");

    let mut runtime =
        ExpressionRuntime::new(&engine, [output], [(3.0, 0.0, 0.0), (4.0, 0.0, 0.0)]).unwrap();

    assert_eq!(runtime.entries().len(), 3);
    assert_eq!(runtime.parameter_id(base), Some(RuntimeId(0)));
    assert_eq!(runtime.parameter_id(scaled), Some(RuntimeId(1)));
    assert_eq!(runtime.outputs()[0].runtime_id, RuntimeId(2));
    assert!(matches!(runtime.entries()[0], RuntimeEntry::Constant(5.0)));
    assert!(matches!(runtime.entries()[1], RuntimeEntry::Program(_)));
    assert_eq!(runtime.output_values().collect::<Vec<_>>(), [None]);

    runtime.evaluate_space().unwrap();
    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [Some(RuntimeValues::PerCoordinate(&[20.0, 25.0]))]
    );
}

#[test]
fn maps_dense_entries_to_engine_expressions_and_attributes_parameter_failures() {
    let mut engine = Engine::default();
    let singular = parameter(&mut engine, "singular", "1 / $x");
    let singular_expression = engine.parameter(singular).unwrap().expression_id();
    let (output, _) = engine.create_expression("singular + 1");
    let mut runtime = ExpressionRuntime::new(&engine, [output, output], [(0.0, 0.0, 0.0)]).unwrap();

    assert_eq!(runtime.entries().len(), 2);
    assert_eq!(
        runtime.source_expression_id(RuntimeId(0)),
        Some(singular_expression)
    );
    assert_eq!(runtime.source_expression_id(RuntimeId(1)), Some(output));
    assert_eq!(runtime.source_expression_id(RuntimeId(2)), None);
    assert_eq!(runtime.outputs().len(), 2);
    assert_eq!(runtime.outputs()[0].runtime_id, RuntimeId(1));
    assert_eq!(runtime.outputs()[1].runtime_id, RuntimeId(1));

    assert!(matches!(
        runtime.evaluate_space(),
        Err(RuntimeError::Numerical {
            entry: RuntimeId(0),
            expression_id,
            source: NumericalError::DivisionByZero,
            ..
        }) if expression_id == singular_expression
    ));
    assert_eq!(runtime.output_values().collect::<Vec<_>>(), [None, None]);
}

#[test]
fn folds_transitive_constant_entries_and_is_independent_from_engine() {
    let mut engine = Engine::default();
    let base = parameter(&mut engine, "base", "2 + 3");
    parameter(&mut engine, "squared", "pow(base, 2)");
    let (output, _) = engine.create_expression("squared + base");

    let runtime = ExpressionRuntime::new(&engine, [output], [(0.0, 0.0, 0.0)]).unwrap();
    assert!(
        runtime
            .entries()
            .iter()
            .all(|entry| matches!(entry, RuntimeEntry::Constant(_)))
    );
    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [Some(RuntimeValues::Uniform(30.0))]
    );

    engine.set_parameter_expression(base, "100").unwrap();
    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [Some(RuntimeValues::Uniform(30.0))]
    );
}

#[test]
fn compiles_specialized_register_instructions() {
    let mut engine = Engine::default();
    let (output, _) = engine.create_expression("sin($x^2) + max($y, $z)");
    let runtime = ExpressionRuntime::new(&engine, [output], [(0.0, 0.0, 0.0)]).unwrap();
    let RuntimeEntry::Program(program) = &runtime.entries()[0] else {
        panic!("expected a program");
    };

    assert!(
        program
            .instructions()
            .iter()
            .any(|instruction| matches!(instruction, Instruction::Square(_)))
    );
    assert!(
        program
            .instructions()
            .iter()
            .any(|instruction| matches!(instruction, Instruction::Sin(_)))
    );
    assert!(
        program
            .instructions()
            .iter()
            .any(|instruction| matches!(instruction, Instruction::Max(_, _)))
    );
    assert_eq!(
        program.result().0 as usize,
        program.instructions().len() - 1
    );
}

#[test]
fn retains_literal_power_specializations_for_both_syntaxes() {
    let mut engine = Engine::default();
    let expression_ids = ["$x^2", "pow($x, 2)", "$x^-1", "pow($x, -1)"]
        .map(|source| engine.create_expression(source).0);
    let runtime = ExpressionRuntime::new(&engine, expression_ids, [Coordinate::default()]).unwrap();

    for (entry, expected) in runtime
        .entries()
        .iter()
        .zip(["square", "square", "inv", "inv"])
    {
        let RuntimeEntry::Program(program) = entry else {
            panic!("expected a program");
        };
        let specialized = program.instructions().last().unwrap();
        assert!(
            matches!(
                (specialized, expected),
                (Instruction::Square(_), "square") | (Instruction::Inv(_), "inv")
            ),
            "expected {expected}, received {specialized:?}"
        );
    }
}

#[test]
fn sizes_scalar_and_field_scratch_independently() {
    let mut engine = Engine::default();
    let mut time_terms = vec![String::from("$t"); 256];
    while time_terms.len() > 1 {
        time_terms = time_terms
            .chunks(2)
            .map(|terms| match terms {
                [left, right] => format!("({left} + {right})"),
                [last] => last.clone(),
                _ => unreachable!("chunks contain one or two terms"),
            })
            .collect();
    }
    let (time, _) = engine.create_expression(time_terms.pop().unwrap());
    let (space, _) = engine.create_expression("$x + 1");
    let coordinates = vec![Coordinate::default(); FIELD_CHUNK_SIZE];

    let runtime = ExpressionRuntime::new(&engine, [time, space], coordinates).unwrap();

    assert!(runtime.scalar_registers.len() > 500);
    assert_eq!(runtime.max_field_registers, 3);
    assert_eq!(runtime.field_registers.len(), 3 * FIELD_CHUNK_SIZE);
}

#[test]
fn reports_build_and_runtime_numerical_errors() {
    let mut engine = Engine::default();
    let (unused_invalid, _) = engine.create_expression("missing + 1");
    let (output, _) = engine.create_expression("1 / $x");

    let mut runtime =
        ExpressionRuntime::new(&engine, [output], [(1.0, 0.0, 0.0), (0.0, 0.0, 0.0)]).unwrap();
    assert!(
        runtime
            .outputs()
            .iter()
            .all(|item| item.expression_id != unused_invalid)
    );

    assert!(matches!(
        runtime.evaluate_space(),
        Err(RuntimeError::Numerical {
            coordinate: Some(1),
            source: NumericalError::DivisionByZero,
            ..
        })
    ));
    assert!(matches!(
        runtime.evaluate_time(Real::NAN),
        Err(RuntimeError::NonFiniteTime)
    ));

    assert!(matches!(
        ExpressionRuntime::new(
            &engine,
            [unused_invalid],
            std::iter::empty::<Coordinate>(),
        )
        .unwrap_err(),
        RuntimeBuildError::Expression {
            expression_id,
            source: RuntimeBuildErrorKind::Engine(EngineError::Dependency(_)),
        } if expression_id == unused_invalid
    ));
}

#[test]
fn preserves_requested_output_order_and_duplicates() {
    let mut engine = Engine::default();
    let (first, _) = engine.create_expression("$x + 1");
    let (second, _) = engine.create_expression("$x + 2");
    let runtime =
        ExpressionRuntime::new(&engine, [second, first, second], [(0.0, 0.0, 0.0)]).unwrap();

    assert_eq!(runtime.entries().len(), 2);
    assert_eq!(runtime.outputs()[0].expression_id, second);
    assert_eq!(runtime.outputs()[1].expression_id, first);
    assert_eq!(
        runtime.outputs()[2].runtime_id,
        runtime.outputs()[0].runtime_id
    );
}

#[test]
fn bytecode_math_matches_interactive_engine_evaluation() {
    let mut engine = Engine::default();
    let sources = [
        "abs(-$x)",
        "sqrt(abs($x))",
        "cbrt($x)",
        "exp($x)",
        "exp2($x)",
        "ln(abs($x) + 1)",
        "log2(abs($x) + 1)",
        "log10(abs($x) + 1)",
        "sin($x)",
        "cos($x)",
        "tan($x)",
        "asin(tanh($x))",
        "acos(tanh($x))",
        "atan($x)",
        "sinh($x)",
        "cosh($x)",
        "tanh($x)",
        "asinh($x)",
        "acosh(abs($x) + 1)",
        "atanh(tanh($x))",
        "floor($x)",
        "ceil($x)",
        "round($x)",
        "trunc($x)",
        "fract($x)",
        "signum($x)",
        "atan2($y, $x)",
        "hypot($x, $y)",
        "min($x, $y)",
        "max($x, $y)",
        "pow(abs($x) + 1, $y)",
        "log(abs($x) + 1, $y)",
        "microstrip_z($y, 1.6, 4.5)",
        "microstrip_w(50, 1.6 + $x, 4.5, 0.035)",
        "cpwg_w(50, 0.25, $y, 4.5)",
        "coupled_stripline_z_odd($x + 0.1, 0.2, $y, 4)",
    ];
    let expression_ids: Vec<_> = sources
        .iter()
        .map(|source| engine.create_expression(*source).0)
        .collect();
    let coordinate = Coordinate::new(0.3, 2.0, 0.0);

    engine.set_variable(VarKind::X, coordinate.x).unwrap();
    engine.set_variable(VarKind::Y, coordinate.y).unwrap();
    let expected: Vec<_> = expression_ids
        .iter()
        .map(|&id| engine.eval(id).unwrap())
        .collect();

    let mut runtime = ExpressionRuntime::new(&engine, expression_ids, [coordinate]).unwrap();
    runtime.evaluate_space().unwrap();
    let actual: Vec<_> = runtime
        .output_values()
        .map(|values| match values.unwrap() {
            RuntimeValues::PerCoordinate(values) => values[0],
            RuntimeValues::Uniform(_) => panic!("expected coordinate values"),
        })
        .collect();

    assert_eq!(actual, expected);
}

#[test]
fn canonical_power_matches_engine_exactly_for_field_programs() {
    const SQUARE_BASE: Real = 15.427_248_620_541_512;
    const INVERSE_BASE: Real = 9_736_952_537_270.89;
    const INVERSE_SCALE: Real = 1e29;

    let mut engine = Engine::default();
    let sources = [
        "floor($x^2)",
        "floor(pow($x, 2))",
        "floor(1e29 * $y^-1)",
        "floor(1e29 * pow($y, -1))",
        "floor($x^$z)",
        "floor(pow($x, $z))",
        "floor(1e29 * $y^$z)",
        "floor(1e29 * pow($y, $z))",
    ];
    let expression_ids: Vec<_> = sources
        .iter()
        .map(|source| engine.create_expression(*source).0)
        .collect();
    let coordinates = [
        Coordinate::new(SQUARE_BASE, INVERSE_BASE, 2.0),
        Coordinate::new(SQUARE_BASE, INVERSE_BASE, -1.0),
    ];

    let mut expected = Vec::new();
    for coordinate in coordinates {
        engine.set_variable(VarKind::X, coordinate.x).unwrap();
        engine.set_variable(VarKind::Y, coordinate.y).unwrap();
        engine.set_variable(VarKind::Z, coordinate.z).unwrap();
        expected.push(
            expression_ids
                .iter()
                .map(|&id| engine.eval(id).unwrap())
                .collect::<Vec<_>>(),
        );
    }

    let mut runtime = ExpressionRuntime::new(&engine, expression_ids, coordinates).unwrap();
    runtime.evaluate_space().unwrap();

    for (output_index, values) in runtime.output_values().enumerate() {
        let RuntimeValues::PerCoordinate(values) = values.unwrap() else {
            panic!("expected a coordinate field");
        };
        for (coordinate_index, &actual) in values.iter().enumerate() {
            assert_eq!(
                actual.to_bits(),
                expected[coordinate_index][output_index].to_bits(),
                "field output {output_index} at coordinate {coordinate_index}"
            );
        }
    }

    let squared = (SQUARE_BASE * SQUARE_BASE).floor();
    let inverse = (INVERSE_SCALE * (1.0 / INVERSE_BASE)).floor();
    assert_eq!(squared, 237.0);
    assert_eq!(inverse, 10_270_153_789_619_720.0);
    for output_index in [0, 1, 4, 5] {
        let Some(RuntimeValues::PerCoordinate(values)) =
            runtime.output(output_index).unwrap().values
        else {
            panic!("expected a coordinate field");
        };
        assert_eq!(values[0].to_bits(), squared.to_bits());
    }
    for output_index in [2, 3, 6, 7] {
        let Some(RuntimeValues::PerCoordinate(values)) =
            runtime.output(output_index).unwrap().values
        else {
            panic!("expected a coordinate field");
        };
        let coordinate_index = usize::from(output_index >= 6);
        assert_eq!(values[coordinate_index].to_bits(), inverse.to_bits());
    }
}

#[test]
fn canonical_power_matches_engine_exactly_for_scalar_programs() {
    assert_time_power_pair(
        ["floor($t^2)", "floor(pow($t, 2))"],
        15.427_248_620_541_512,
        237.0,
    );
    assert_time_power_pair(
        ["floor(1e29 * $t^-1)", "floor(1e29 * pow($t, -1))"],
        9_736_952_537_270.89,
        10_270_153_789_619_720.0,
    );
    assert_time_power_pair(
        [
            "floor(15.427248620541512^$t)",
            "floor(pow(15.427248620541512, $t))",
        ],
        2.0,
        237.0,
    );
    assert_time_power_pair(
        [
            "floor(1e29 * 9736952537270.89^$t)",
            "floor(1e29 * pow(9736952537270.89, $t))",
        ],
        -1.0,
        10_270_153_789_619_720.0,
    );
}

#[test]
fn canonical_power_errors_match_for_specialized_and_generic_field_programs() {
    for source in ["$x^-1", "pow($x, -1)", "$x^$z", "pow($x, $z)"] {
        assert_field_power_error(source, 0.0, -1.0, NumericalError::DivisionByZero);
        assert_field_power_error(source, Real::from_bits(1), -1.0, NumericalError::Inverse);
    }

    for source in ["$x^2", "pow($x, 2)", "$x^$z", "pow($x, $z)"] {
        assert_field_power_error(
            source,
            Real::MAX,
            2.0,
            NumericalError::Operator(crate::expressions::ast::BinOpKind::Pow),
        );
    }
}

fn assert_time_power_pair(sources: [&str; 2], time: Real, expected: Real) {
    let mut engine = Engine::default();
    let expression_ids = sources.map(|source| engine.create_expression(source).0);
    engine.set_variable(VarKind::T, time).unwrap();

    for &expression_id in &expression_ids {
        assert_eq!(
            engine.eval(expression_id).unwrap().to_bits(),
            expected.to_bits()
        );
    }

    let mut runtime =
        ExpressionRuntime::new(&engine, expression_ids, std::iter::empty::<Coordinate>()).unwrap();
    runtime.evaluate_time(time).unwrap();

    for values in runtime.output_values() {
        let Some(RuntimeValues::Uniform(actual)) = values else {
            panic!("expected a uniform value");
        };
        assert_eq!(actual.to_bits(), expected.to_bits());
    }
}

fn assert_field_power_error(source: &str, base: Real, exponent: Real, expected: NumericalError) {
    let mut engine = Engine::default();
    let (expression_id, _) = engine.create_expression(source);
    engine.set_variable(VarKind::X, base).unwrap();
    engine.set_variable(VarKind::Z, exponent).unwrap();

    let engine_error = match engine.eval(expression_id) {
        Err(EngineError::Evaluation(crate::expressions::engine::EvaluationError::Numerical(
            error,
        ))) => error,
        result => panic!("expected an Engine numerical error, received {result:?}"),
    };
    assert_eq!(engine_error, expected);

    let mut runtime =
        ExpressionRuntime::new(&engine, [expression_id], [(base, 0.0, exponent)]).unwrap();
    let runtime_error = match runtime.evaluate_space() {
        Err(RuntimeError::Numerical { source, .. }) => source,
        result => panic!("expected a Runtime numerical error, received {result:?}"),
    };
    assert_eq!(runtime_error, expected);
}

#[test]
fn evaluates_and_invalidates_dependency_groups_explicitly() {
    let mut engine = Engine::default();
    parameter(&mut engine, "base", "2");
    parameter(&mut engine, "temporal", "base + $t");
    parameter(&mut engine, "spatial", "base * $x + $y");
    parameter(&mut engine, "combined", "temporal + spatial + $z * $t");
    let (constant, _) = engine.create_expression("base");
    let (time, _) = engine.create_expression("temporal");
    let (space, _) = engine.create_expression("spatial");
    let (space_time, _) = engine.create_expression("combined");
    let mut runtime = ExpressionRuntime::new(
        &engine,
        [constant, time, space, space_time],
        [(1.0, 10.0, 2.0), (2.0, 20.0, 3.0)],
    )
    .unwrap();

    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [Some(RuntimeValues::Uniform(2.0)), None, None, None]
    );

    runtime.evaluate_space().unwrap();
    assert_eq!(
        runtime.output(2).unwrap().values,
        Some(RuntimeValues::PerCoordinate(&[12.0, 24.0]))
    );
    assert_eq!(runtime.output(1).unwrap().values, None);
    assert_eq!(runtime.output(3).unwrap().values, None);

    runtime.evaluate_time(3.0).unwrap();
    assert_eq!(
        runtime.output(1).unwrap().values,
        Some(RuntimeValues::Uniform(5.0))
    );
    assert_eq!(runtime.output(3).unwrap().values, None);

    runtime.evaluate_time_space(3.0).unwrap();
    assert_eq!(
        runtime.output(3).unwrap().values,
        Some(RuntimeValues::PerCoordinate(&[23.0, 38.0]))
    );

    runtime.evaluate_time(4.0).unwrap();
    assert_eq!(
        runtime.output(1).unwrap().values,
        Some(RuntimeValues::Uniform(6.0))
    );
    assert_eq!(runtime.output(3).unwrap().values, None);

    runtime.evaluate_time_space(4.0).unwrap();
    assert_eq!(
        runtime.output(3).unwrap().values,
        Some(RuntimeValues::PerCoordinate(&[26.0, 42.0]))
    );

    runtime.evaluate_space().unwrap();
    assert_eq!(runtime.output(3).unwrap().values, None);
}

#[test]
fn evaluate_all_rejects_non_finite_time_without_changing_valid_state() {
    let mut engine = Engine::default();
    let (space, _) = engine.create_expression("$x + 1");
    let (time, _) = engine.create_expression("$t + 1");
    let (space_time, _) = engine.create_expression("$x + $t");
    let mut runtime =
        ExpressionRuntime::new(&engine, [space, time, space_time], [(1.0, 0.0, 0.0)]).unwrap();
    runtime.evaluate_all(2.0).unwrap();

    let generations = [
        (runtime.time.generation, runtime.time.evaluated_generation),
        (runtime.space.generation, runtime.space.evaluated_generation),
        (
            runtime.space_time.generation,
            runtime.space_time.evaluated_generation,
        ),
    ];
    let current_time = runtime.current_time.to_bits();

    assert_eq!(
        runtime.evaluate_all(Real::NAN),
        Err(RuntimeError::NonFiniteTime)
    );
    assert_eq!(
        [
            (runtime.time.generation, runtime.time.evaluated_generation),
            (runtime.space.generation, runtime.space.evaluated_generation),
            (
                runtime.space_time.generation,
                runtime.space_time.evaluated_generation,
            ),
        ],
        generations
    );
    assert_eq!(runtime.current_time.to_bits(), current_time);
    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [
            Some(RuntimeValues::PerCoordinate(&[2.0])),
            Some(RuntimeValues::Uniform(3.0)),
            Some(RuntimeValues::PerCoordinate(&[3.0])),
        ]
    );
}

#[test]
fn later_entry_failure_hides_the_whole_group_until_retry() {
    let mut engine = Engine::default();
    let (first, _) = engine.create_expression("$x + 1");
    let (second, _) = engine.create_expression("1 / $x");
    let mut runtime =
        ExpressionRuntime::new(&engine, [first, second], [(1.0, 0.0, 0.0), (0.0, 0.0, 0.0)])
            .unwrap();

    assert!(matches!(
        runtime.evaluate_space(),
        Err(RuntimeError::Numerical {
            entry: RuntimeId(1),
            coordinate: Some(1),
            source: NumericalError::DivisionByZero,
            ..
        })
    ));
    assert_eq!(runtime.output_values().collect::<Vec<_>>(), [None, None]);

    runtime
        .set_coordinates([(1.0, 0.0, 0.0), (2.0, 0.0, 0.0)])
        .unwrap();
    runtime.evaluate_space().unwrap();
    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [
            Some(RuntimeValues::PerCoordinate(&[2.0, 3.0])),
            Some(RuntimeValues::PerCoordinate(&[1.0, 0.5])),
        ]
    );
}

#[test]
fn evaluate_all_keeps_an_earlier_successful_group_published_on_failure() {
    let (mut runtime, [space, time, space_time]) = time_group_failure_runtime();

    assert!(matches!(
        runtime.evaluate_all(0.0),
        Err(RuntimeError::Numerical {
            expression_id,
            source: NumericalError::DivisionByZero,
            ..
        }) if expression_id == time
    ));
    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [Some(RuntimeValues::PerCoordinate(&[2.0])), None, None,]
    );
    assert_eq!(runtime.outputs()[0].expression_id, space);
    assert_eq!(runtime.outputs()[2].expression_id, space_time);
}

#[test]
fn time_space_keeps_an_earlier_successful_prerequisite_published_on_failure() {
    let mut engine = Engine::default();
    let (space, _) = engine.create_expression("$x + 1");
    let (time, _) = engine.create_expression("$t + 1");
    let (space_time, _) = engine.create_expression("1 / ($x - $t)");
    let mut runtime =
        ExpressionRuntime::new(&engine, [space, time, space_time], [(1.0, 0.0, 0.0)]).unwrap();

    assert!(matches!(
        runtime.evaluate_time_space(1.0),
        Err(RuntimeError::Numerical {
            expression_id,
            source: NumericalError::DivisionByZero,
            ..
        }) if expression_id == space_time
    ));
    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [
            Some(RuntimeValues::PerCoordinate(&[2.0])),
            Some(RuntimeValues::Uniform(2.0)),
            None,
        ]
    );
    assert_eq!(runtime.outputs()[0].expression_id, space);
    assert_eq!(runtime.outputs()[2].expression_id, space_time);
}

fn time_group_failure_runtime() -> (ExpressionRuntime, [ExpressionId; 3]) {
    let mut engine = Engine::default();
    let (space, _) = engine.create_expression("$x + 1");
    let (time, _) = engine.create_expression("1 / $t");
    let (space_time, _) = engine.create_expression("$x + $t");
    let runtime =
        ExpressionRuntime::new(&engine, [space, time, space_time], [(1.0, 0.0, 0.0)]).unwrap();

    (runtime, [space, time, space_time])
}

#[test]
fn time_space_evaluation_initializes_prerequisite_groups() {
    let mut engine = Engine::default();
    parameter(&mut engine, "temporal", "$t + 1");
    parameter(&mut engine, "spatial", "$x * 2");
    let (output, _) = engine.create_expression("temporal + spatial");
    let mut runtime = ExpressionRuntime::new(&engine, [output], [(2.0, 0.0, 0.0)]).unwrap();

    runtime.evaluate_time_space(3.0).unwrap();

    assert_eq!(
        runtime.output(0).unwrap().values,
        Some(RuntimeValues::PerCoordinate(&[8.0]))
    );
}

#[test]
fn fills_uniform_and_coordinate_outputs_on_request() {
    let mut engine = Engine::default();
    let (uniform, _) = engine.create_expression("7");
    let (field, _) = engine.create_expression("$x + 1");
    let mut runtime = ExpressionRuntime::new(
        &engine,
        [uniform, field],
        [(1.0, 0.0, 0.0), (3.0, 0.0, 0.0)],
    )
    .unwrap();
    let mut destination = [0.0; 2];

    runtime.fill_output(0, &mut destination).unwrap();
    assert_eq!(destination, [7.0, 7.0]);
    assert_eq!(
        runtime.fill_output(1, &mut destination),
        Err(FillOutputError::NotEvaluated(field))
    );
    assert_eq!(
        runtime.fill_output(0, &mut [0.0]),
        Err(FillOutputError::LengthMismatch {
            expected: 2,
            actual: 1,
        })
    );
    assert_eq!(
        runtime.fill_output(2, &mut destination),
        Err(FillOutputError::InvalidOutputIndex)
    );

    runtime.evaluate_space().unwrap();
    runtime.fill_output(1, &mut destination).unwrap();
    assert_eq!(destination, [2.0, 4.0]);
}

#[test]
fn validates_coordinates_and_handles_empty_batches() {
    let mut engine = Engine::default();
    let (output, _) = engine.create_expression("$x + 1");

    assert!(matches!(
        ExpressionRuntime::new(&engine, [output], [(0.0, Real::INFINITY, 0.0)]),
        Err(RuntimeBuildError::Coordinates(CoordinateError {
            coordinate: 0,
            axis: VarKind::Y,
        }))
    ));

    let mut runtime =
        ExpressionRuntime::new(&engine, [output], std::iter::empty::<Coordinate>()).unwrap();
    runtime.evaluate_space().unwrap();
    assert_eq!(
        runtime.output(0).unwrap().values,
        Some(RuntimeValues::PerCoordinate(&[]))
    );
    assert_eq!(runtime.coordinate_count(), 0);
}

#[test]
fn handles_an_empty_selected_expression_list() {
    let engine = Engine::default();
    let mut runtime = ExpressionRuntime::new(
        &engine,
        std::iter::empty::<ExpressionId>(),
        [(1.0, 2.0, 3.0)],
    )
    .unwrap();

    assert!(runtime.entries().is_empty());
    assert!(runtime.outputs().is_empty());
    assert_eq!(runtime.coordinate_count(), 1);
    runtime.evaluate_all(2.0).unwrap();
    runtime.set_coordinates([(4.0, 5.0, 6.0)]).unwrap();
    assert_eq!(runtime.output_values().count(), 0);
}

#[test]
fn errors_report_the_global_coordinate_across_chunks() {
    let mut engine = Engine::default();
    let (output, _) = engine.create_expression("1 / $x");
    let coordinates = (0..FIELD_CHUNK_SIZE + 2).map(|index| {
        if index == FIELD_CHUNK_SIZE + 1 {
            (0.0, 0.0, 0.0)
        } else {
            (1.0, 0.0, 0.0)
        }
    });
    let mut runtime = ExpressionRuntime::new(&engine, [output], coordinates).unwrap();

    assert!(matches!(
        runtime.evaluate_space(),
        Err(RuntimeError::Numerical {
            coordinate: Some(coordinate),
            source: NumericalError::DivisionByZero,
            ..
        }) if coordinate == FIELD_CHUNK_SIZE + 1
    ));
    assert_eq!(runtime.output(0).unwrap().values, None);
}

#[test]
fn field_errors_are_selected_in_bytecode_order_within_a_chunk() {
    let mut engine = Engine::default();
    let (output, _) = engine.create_expression("sqrt($x) + 1 / $y");
    let mut runtime = ExpressionRuntime::new(
        &engine,
        [output],
        [
            (1.0, 0.0, 0.0),  // Fails later at division.
            (-1.0, 1.0, 0.0), // Fails earlier in bytecode at square root.
        ],
    )
    .unwrap();

    assert!(matches!(
        runtime.evaluate_space(),
        Err(RuntimeError::Numerical {
            expression_id,
            coordinate: Some(1),
            source: NumericalError::Function(crate::expressions::ast::MathFunction::Sqrt),
            ..
        }) if expression_id == output
    ));
    assert_eq!(runtime.output(0).unwrap().values, None);
}

#[test]
fn time_errors_are_scalar_and_runtime_can_recover() {
    let mut engine = Engine::default();
    let (output, _) = engine.create_expression("1 / $t");
    let mut runtime = ExpressionRuntime::new(&engine, [output], [(0.0, 0.0, 0.0)]).unwrap();

    assert!(matches!(
        runtime.evaluate_time(0.0),
        Err(RuntimeError::Numerical {
            coordinate: None,
            source: NumericalError::DivisionByZero,
            ..
        })
    ));
    assert_eq!(runtime.output(0).unwrap().values, None);

    runtime.evaluate_time(2.0).unwrap();
    assert_eq!(
        runtime.output(0).unwrap().values,
        Some(RuntimeValues::Uniform(0.5))
    );
}

#[test]
fn replaces_the_complete_discretization_without_recompiling() {
    let mut engine = Engine::default();
    let (constant, _) = engine.create_expression("2");
    let (time, _) = engine.create_expression("$t + 1");
    let (space, _) = engine.create_expression("$x + 2 * $y + 3 * $z");
    let (space_time, _) = engine.create_expression("$x * $t");
    let mut runtime = ExpressionRuntime::new(
        &engine,
        [constant, time, space, space_time],
        [(1.0, 2.0, 3.0)],
    )
    .unwrap();
    let original_outputs = runtime.outputs().to_vec();

    runtime.evaluate_all(4.0).unwrap();
    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [
            Some(RuntimeValues::Uniform(2.0)),
            Some(RuntimeValues::Uniform(5.0)),
            Some(RuntimeValues::PerCoordinate(&[14.0])),
            Some(RuntimeValues::PerCoordinate(&[4.0])),
        ]
    );

    runtime
        .set_coordinates([(10.0, 0.0, 0.0), (20.0, 1.0, 0.0), (30.0, 0.0, 1.0)])
        .unwrap();

    assert_eq!(runtime.outputs(), original_outputs);
    assert_eq!(runtime.coordinate_count(), 3);
    assert_eq!(
        runtime.coordinates().collect::<Vec<_>>(),
        [
            Coordinate::new(10.0, 0.0, 0.0),
            Coordinate::new(20.0, 1.0, 0.0),
            Coordinate::new(30.0, 0.0, 1.0),
        ]
    );
    assert_eq!(
        runtime.output_values().collect::<Vec<_>>(),
        [
            Some(RuntimeValues::Uniform(2.0)),
            Some(RuntimeValues::Uniform(5.0)),
            None,
            None,
        ]
    );

    runtime.evaluate_space().unwrap();
    runtime.evaluate_time_space(4.0).unwrap();
    assert_eq!(
        runtime.output(2).unwrap().values,
        Some(RuntimeValues::PerCoordinate(&[10.0, 22.0, 33.0]))
    );
    assert_eq!(
        runtime.output(3).unwrap().values,
        Some(RuntimeValues::PerCoordinate(&[40.0, 80.0, 120.0]))
    );
}

#[test]
fn coordinate_replacement_resizes_scratch_across_chunk_boundary() {
    let mut engine = Engine::default();
    let (space, _) = engine.create_expression("$x + 1");
    let coordinates = (0..FIELD_CHUNK_SIZE + 1).map(|index| (index as Real, 0.0, 0.0));
    let mut runtime = ExpressionRuntime::new(&engine, [space], coordinates).unwrap();

    runtime.evaluate_space().unwrap();
    assert_eq!(runtime.field_registers.len(), 3 * FIELD_CHUNK_SIZE);
    assert_eq!(
        runtime.output(0).unwrap().values,
        Some(RuntimeValues::PerCoordinate(
            &(1..=FIELD_CHUNK_SIZE + 1)
                .map(|value| value as Real)
                .collect::<Vec<_>>()
        ))
    );

    runtime
        .set_coordinates([(10.0, 0.0, 0.0), (20.0, 0.0, 0.0)])
        .unwrap();
    runtime.evaluate_space().unwrap();
    assert_eq!(runtime.field_registers.len(), 6);
    assert_eq!(
        runtime.output(0).unwrap().values,
        Some(RuntimeValues::PerCoordinate(&[11.0, 21.0]))
    );

    let coordinates = (0..FIELD_CHUNK_SIZE + 3).map(|index| (index as Real, 0.0, 0.0));
    runtime.set_coordinates(coordinates).unwrap();
    runtime.evaluate_space().unwrap();
    let Some(RuntimeValues::PerCoordinate(values)) = runtime.output(0).unwrap().values else {
        panic!("expected coordinate values");
    };
    assert_eq!(runtime.field_registers.len(), 3 * FIELD_CHUNK_SIZE);
    assert_eq!(values.len(), FIELD_CHUNK_SIZE + 3);
    assert_eq!(values[FIELD_CHUNK_SIZE - 1], FIELD_CHUNK_SIZE as Real);
    assert_eq!(values[FIELD_CHUNK_SIZE], FIELD_CHUNK_SIZE as Real + 1.0);
    assert_eq!(values[FIELD_CHUNK_SIZE + 2], FIELD_CHUNK_SIZE as Real + 3.0);
}

#[test]
fn invalid_coordinate_replacement_is_transactional() {
    let mut engine = Engine::default();
    let (space, _) = engine.create_expression("$x + 1");
    let mut runtime = ExpressionRuntime::new(&engine, [space], [(2.0, 3.0, 4.0)]).unwrap();
    runtime.evaluate_space().unwrap();

    assert_eq!(
        runtime.set_coordinates([(10.0, Real::NAN, 30.0)]),
        Err(CoordinateError {
            coordinate: 0,
            axis: VarKind::Y,
        })
    );
    assert_eq!(
        runtime.coordinates().collect::<Vec<_>>(),
        [Coordinate::new(2.0, 3.0, 4.0)]
    );
    assert_eq!(
        runtime.output(0).unwrap().values,
        Some(RuntimeValues::PerCoordinate(&[3.0]))
    );
}

#[test]
fn group_generations_use_zero_only_as_the_unevaluated_sentinel() {
    let mut empty = GroupState::new(Vec::new());
    assert!(empty.is_valid());
    empty.invalidate();
    assert_eq!(empty.generation, 1);
    assert!(empty.is_valid());

    let mut group = GroupState::new(vec![RuntimeId(2), RuntimeId(5)]);
    assert_eq!(group.generation, 1);
    assert_eq!(group.evaluated_generation, 0);
    assert!(!group.is_valid());

    group.mark_evaluated();
    assert!(group.is_valid());

    group.invalidate();
    assert_eq!(group.generation, 2);
    assert_eq!(group.evaluated_generation, 1);
    assert!(!group.is_valid());

    group.generation = u64::MAX;
    group.evaluated_generation = u64::MAX;
    group.invalidate();
    assert_eq!(group.generation, 1);
    assert_eq!(group.evaluated_generation, 0);
    assert!(!group.is_valid());
}

#[test]
fn folds_copy_indices_into_constants_and_shares_what_uses_none() {
    let mut engine = Engine::default();
    let base = parameter(&mut engine, "base", "0.2 + 1");
    let graded = parameter(&mut engine, "graded", "base + $i * 0.05");
    let (constant, _) = engine.create_expression("graded * 2");
    let (timed, _) = engine.create_expression("graded * sin($t - $i)");
    let copy = |i| CopyIndex {
        i,
        n: 7,
        ..CopyIndex::ZERO
    };
    let outputs = [
        (constant, copy(0)),
        (constant, copy(3)),
        (timed, copy(3)),
        // $n is not used: the same entries as copy 3.
        (constant, CopyIndex { n: 0, ..copy(3) }),
    ];
    let mut runtime = ExpressionRuntime::with_copies(&engine, outputs, [(0.0, 0.0, 0.0)]).unwrap();

    let entry = |k: usize| &runtime.entries()[runtime.outputs()[k].runtime_id.0];
    assert!(matches!(entry(0), RuntimeEntry::Constant(v) if (v - 2.4).abs() < 1e-12));
    assert!(matches!(entry(1), RuntimeEntry::Constant(v) if (v - 2.7).abs() < 1e-12));
    assert!(
        matches!(entry(2), RuntimeEntry::Program(p) if p.dependency_class() == DependencyClass::Time)
    );
    assert_eq!(
        runtime.outputs()[1].runtime_id,
        runtime.outputs()[3].runtime_id
    );
    // `base` is built once, for every copy.
    assert_eq!(runtime.parameter_id(base), Some(RuntimeId(0)));
    assert_eq!(runtime.parameter_id(graded), Some(RuntimeId(1)));

    runtime.evaluate_time(4.0).unwrap();
    let Some(RuntimeValues::Uniform(value)) = runtime.output(2).unwrap().values else {
        panic!("a time-varying output is uniform");
    };
    assert!((value - 1.35 * 1.0f64.sin()).abs() < 1e-12);
}
