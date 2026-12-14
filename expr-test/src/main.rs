use expr_test::{
    engine::{Engine, EngineError},
    runtime::{ExpressionRuntime, RuntimeValues},
};
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut engine = Engine::default();
    create_demo_parameters(&mut engine)?;

    let constant_source = "pow((combined + diameter) / length, 2) + squared * angle_factor \
         - diameter * base + log_factor + correction - min(diagonal, length)";
    let (constant_id, _) = engine.create_expression(constant_source);
    let (time_id, _) = engine.create_expression("angle_factor * sin($t)");
    let (space_id, _) = engine.create_expression("length * $x + diameter * $y");
    let (space_time_id, _) = engine.create_expression("length * $x + angle_factor * sin($t)");

    let constant = engine.simplified_expression(constant_id)?;
    println!("Constant source:     {constant_source}");
    println!("Simplified constant: {}", constant.normalized_text());

    let mut runtime = ExpressionRuntime::new(
        &engine,
        [constant_id, time_id, space_id, space_time_id],
        [(1.0, 0.0, 0.0), (2.0, 1.0, 0.0), (3.0, 0.0, 1.0)],
    )?;
    let time = std::f64::consts::FRAC_PI_2;
    runtime.evaluate_time_space(time)?;
    print_outputs("First discretization", &runtime);

    runtime.set_coordinates([(10.0, 0.0, 0.0), (20.0, 0.0, 0.0)])?;
    runtime.evaluate_time_space(time)?;
    print_outputs("Second discretization", &runtime);

    Ok(())
}

fn create_demo_parameters(engine: &mut Engine) -> Result<(), EngineError> {
    engine.create_parameter("base", "", "2 + 3")?; // 5
    engine.create_parameter("squared", "", "pow(base, 2)")?; // 25
    engine.create_parameter("length", "", "sqrt(squared) + 1")?; // 6
    engine.create_parameter("diameter", "", "length * 2")?; // 12
    engine.create_parameter("perimeter_units", "", "diameter + squared - base")?; // 32
    engine.create_parameter("diagonal", "", "hypot(length, 8)")?; // 10
    engine.create_parameter("angle_factor", "", "sin(PI / 2) + cos(0)")?; // 2
    engine.create_parameter("log_factor", "", "log(256, 2)")?; // 8
    engine.create_parameter("bounded", "", "max(min(squared, 20), base)")?; // 20
    engine.create_parameter("correction", "", "abs(base - length) + cbrt(27)")?; // 4
    engine.create_parameter(
        "combined",
        "",
        "(perimeter_units + diagonal) * angle_factor + log_factor + bounded - correction",
    )?; // 108

    Ok(())
}

fn print_outputs(label: &str, runtime: &ExpressionRuntime) {
    println!("\n{label}:");
    for (output, values) in runtime.outputs().iter().zip(runtime.output_values()) {
        match values {
            Some(RuntimeValues::Uniform(value)) => {
                println!("  expression {}: uniform {value}", output.expression_id);
            }
            Some(RuntimeValues::PerCoordinate(values)) => {
                println!("  expression {}: {values:?}", output.expression_id);
            }
            None => println!("  expression {}: not evaluated", output.expression_id),
        }
    }
}
