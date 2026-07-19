use anyhow::Context;
use clap::{Parser, Subcommand};
use maki_codex::{
    api::MakiServer,
    doctor,
    state::{default_state_root, ensure_hmac_key},
    worker,
};
use rmcp::{ServiceExt, transport::stdio};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    name = "maki-codex",
    version,
    about = "Guarded Codex delegation harness for Maki"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Mcp,
    Worker {
        #[arg(long)]
        run_id: Uuid,
    },
    Doctor {
        #[arg(long, default_value_t = false)]
        json: bool,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let plugin_root = std::env::current_exe()?
        .parent()
        .and_then(|path| path.parent())
        .context("cannot locate plugin root")?
        .to_path_buf();
    let state_root = default_state_root()?;
    match Cli::parse().command {
        Commands::Mcp => {
            let key = ensure_hmac_key(&state_root)?;
            let service = MakiServer::new(plugin_root, state_root, key)
                .serve(stdio())
                .await?;
            service.waiting().await?;
        }
        Commands::Worker { run_id } => {
            worker::run_detached(&plugin_root, &state_root, run_id).await?
        }
        Commands::Doctor { json } => {
            let report = doctor::run(&plugin_root, &state_root);
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                for check in &report.checks {
                    println!(
                        "{} {:<24} {}",
                        if check.ok { "ok" } else { "!!" },
                        check.name,
                        check.detail
                    );
                }
            }
            if !report.ok {
                std::process::exit(1);
            }
        }
    }
    Ok(())
}
