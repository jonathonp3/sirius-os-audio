use clap::{Parser, Subcommand};
use sirius_audio_engine::library;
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
    /// Library roots and scanning
    Library {
        /// Database path (default: the app data directory)
        #[arg(long)]
        db: Option<PathBuf>,
        #[command(subcommand)]
        command: LibraryCommands,
    },
}

#[derive(Subcommand)]
enum LibraryCommands {
    /// Add a library root
    AddRoot {
        #[arg(long)]
        path: PathBuf,
    },
    /// Remove a library root
    RemoveRoot {
        #[arg(long)]
        path: PathBuf,
        #[arg(long)]
        purge: bool,
    },
    /// List library roots
    Roots,
    /// Scan a library root
    Scan {
        #[arg(long)]
        path: PathBuf,
        #[arg(long)]
        full: bool,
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
        Commands::Library { db, command } => {
            let conn = open_database(db)?;
            match command {
                LibraryCommands::AddRoot { path } => {
                    let root = library::add_root(&conn, &path)?;
                    println!("{} ({} tracks)", root.path, root.track_count);
                }
                LibraryCommands::RemoveRoot { path, purge } => {
                    let removed = library::remove_root(&conn, &path, purge)?;
                    println!("{}", if removed { "removed" } else { "not found" });
                }
                LibraryCommands::Roots => {
                    for root in library::list_roots(&conn)? {
                        println!("{}	{}", root.path, root.track_count);
                    }
                }
                LibraryCommands::Scan { path, full } => {
                    let report = library::scan(&conn, &path, full)?;
                    println!(
                        "scan {}: {} files, {} added, {} errors",
                        report.scan_id, report.files_seen, report.tracks_added, report.errors
                    );
                }
            }
            Ok(())
        }
    }
}

fn open_database(path: Option<PathBuf>) -> anyhow::Result<rusqlite::Connection> {
    let path = match path {
        Some(path) => path,
        None => sirius_audio_engine::paths::Paths::new()
            .map_err(|error| anyhow::anyhow!("resolving app paths: {error}"))?
            .database_path(),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(sirius_audio_engine::db::open_and_migrate(&path)?)
}
