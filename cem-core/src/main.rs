use tracing::info;

const VERSION: &str = env!("APP_VERSION");

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("CEM_LOG")
                .unwrap_or_else(|_| "cem_core=info".into()),
        )
        .init();

    info!("** CEM version: {} **", VERSION);



    Ok(())
}
