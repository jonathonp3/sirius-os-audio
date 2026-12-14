use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "sirius-audio")]
#[command(about = "Sirius OS Audio engine")]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the daemon
    Daemon {
        /// Database path (default: ~/.local/share/sirius-os-audio/library.db)
        #[arg(long)]
        db: Option<PathBuf>,
    },
    /// Database operations
    Db {
        #[command(subcommand)]
        command: DbCommands,
    },
}

#[derive(Subcommand)]
enum DbCommands {
    /// Migrate the database
    Migrate {
        /// Database path
        #[arg(long)]
        path: PathBuf,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Daemon { db } => {
            println!("Daemon command not yet implemented");
            if let Some(db_path) = db {
                println!("Database path: {}", db_path.display());
            }
            Ok(())
        }
        Commands::Db { command } => match command {
            DbCommands::Migrate { path } => {
                println!("Migrating database at: {}", path.display());
                let conn = sirius_audio_engine::db::open_and_migrate(&path)?;
                let version = sirius_audio_engine::db::schema_version(&conn)?;
                println!("Schema version: {}", version);
                Ok(())
            }
        },
    }
}
