use odezva_core::{
    APP_NAME,
    expressions::{ast::VarKind, engine::Engine},
};
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ODEZVA_LOG")
                .unwrap_or_else(|_| "odezva_core=info".into()),
        )
        .init();

    info!("** {APP_NAME}-Core test code **");

    let mut engine = Engine::default();
    engine.create_parameter("x", "an x value", "10")?;
    let (expression_id, _) = engine.create_expression("x + $t");
    engine.set_variable(VarKind::T, 5.0)?;
    engine.evaluate_pending();

    info!(?expression_id, expression = ?engine.expression_view(expression_id));
    Ok(())
}
