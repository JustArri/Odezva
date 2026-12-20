use clap::Parser;
use odezva_mcp::{
    backend::Http,
    bridge::{Bridge, Service},
};
use rmcp::{ServiceExt, transport::stdio};
use std::{path::PathBuf, sync::Arc};

/// Serves the project editor's and the job services' operations as MCP
/// tools, over stdio.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// The project editor's address.
    #[arg(long, default_value = "http://127.0.0.1:8081")]
    editor: String,

    /// A job service's address; give it once per job service.
    #[arg(long, default_value = "http://127.0.0.1:8082")]
    runtime: Vec<String>,

    /// The book's `src` folder, whose pages become resources; by default
    /// the one this program was built beside, if it is there.
    #[arg(long, value_name = "DIR")]
    book: Option<PathBuf>,

    /// List the tools, and the operations left out and why, then exit.
    #[arg(long)]
    list_tools: bool,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    // Stdout carries the protocol: logs go to stderr.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ODEZVA_LOG")
                .unwrap_or_else(|_| "odezva_mcp=info".into()),
        )
        .init();
    let book = args.book.or_else(|| {
        let built = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../book/src"));
        built.is_dir().then_some(built)
    });
    let mut services = vec![Service::editor(Arc::new(Http::new(&args.editor)))];
    services.extend(
        args.runtime
            .iter()
            .map(|address| Service::jobs(Arc::new(Http::new(address)))),
    );
    let bridge = match Bridge::connect(services, book).await {
        Ok(bridge) => bridge,
        Err(error) => {
            eprintln!("odezva-mcp: {error}");
            std::process::exit(1);
        }
    };
    if args.list_tools {
        for tool in bridge.tools() {
            println!("{}", tool.name);
        }
        for skipped in bridge.skipped() {
            println!("{} (left out: {})", skipped.name, skipped.reason);
        }
        return;
    }
    tracing::info!("serving {} tools over stdio", bridge.tools().len());
    match bridge.serve(stdio()).await {
        Ok(service) => {
            if let Err(error) = service.waiting().await {
                tracing::error!("{error}");
            }
        }
        Err(error) => {
            eprintln!("odezva-mcp: {error}");
            std::process::exit(1);
        }
    }
}
