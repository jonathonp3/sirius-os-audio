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
    /// Check whether the daemon socket accepts connections
    Ping {
        /// Unix socket path (default: $XDG_RUNTIME_DIR/sirius-audio.sock)
        #[arg(long)]
        socket: Option<PathBuf>,
    },
    /// Start the daemon
    Daemon {
        /// Database path (default: ~/.local/share/sirius-os-audio/library.db)
        #[arg(long)]
        db: Option<PathBuf>,
        /// Unix socket path (default: $XDG_RUNTIME_DIR/sirius-audio.sock)
        #[arg(long)]
        socket: Option<PathBuf>,
    },
    /// Run an MCP stdio server that controls a running daemon
    Mcp {
        /// Unix socket path (default: $SIRIUS_AUDIO_SOCKET, then $XDG_RUNTIME_DIR/sirius-audio.sock)
        #[arg(long)]
        socket: Option<PathBuf>,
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
    /// Queue operations
    Queue {
        #[arg(long)]
        db: Option<PathBuf>,
        #[command(subcommand)]
        command: QueueCommands,
    },
    /// Playlist operations
    Playlist {
        #[arg(long)]
        db: Option<PathBuf>,
        #[command(subcommand)]
        command: PlaylistCommands,
    },
}

#[derive(Subcommand)]
enum QueueCommands {
    Get,
    Add {
        #[arg(long)]
        tracks: String,
        #[arg(long)]
        position: Option<i64>,
    },
    Remove {
        #[arg(long)]
        entries: String,
    },
    Reorder {
        #[arg(long)]
        entries: String,
    },
    Clear,
    Volume {
        #[arg(long)]
        value: f64,
    },
    Repeat {
        #[arg(long)]
        mode: String,
    },
    Shuffle {
        #[arg(long)]
        enabled: bool,
    },
}

#[derive(Subcommand)]
enum PlaylistCommands {
    List,
    Get {
        #[arg(long)]
        id: i64,
    },
    Create {
        #[arg(long)]
        name: String,
    },
    Rename {
        #[arg(long)]
        id: i64,
        #[arg(long)]
        name: String,
    },
    Delete {
        #[arg(long)]
        id: i64,
    },
    Add {
        #[arg(long)]
        id: i64,
        #[arg(long)]
        tracks: String,
        #[arg(long)]
        position: Option<i64>,
    },
    Remove {
        #[arg(long)]
        id: i64,
        #[arg(long)]
        entries: String,
    },
    Reorder {
        #[arg(long)]
        id: i64,
        #[arg(long)]
        entries: String,
    },
    Export {
        #[arg(long)]
        id: i64,
        #[arg(long)]
        path: PathBuf,
        #[arg(long)]
        absolute: bool,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        skip_missing: bool,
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
    /// Search tracks
    Search {
        #[arg(long)]
        query: String,
        #[arg(long, default_value_t = 50)]
        limit: i64,
        #[arg(long, default_value_t = 0)]
        offset: i64,
    },
    /// List albums
    Albums {
        #[arg(long, default_value = "")]
        query: String,
        #[arg(long, default_value_t = 50)]
        limit: i64,
        #[arg(long, default_value_t = 0)]
        offset: i64,
    },
    /// List artists
    Artists {
        #[arg(long, default_value = "")]
        query: String,
        #[arg(long, default_value_t = 50)]
        limit: i64,
        #[arg(long, default_value_t = 0)]
        offset: i64,
    },
    /// Show one track
    Track {
        #[arg(long)]
        id: i64,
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
        Commands::Ping { socket } => {
            let paths = sirius_audio_engine::paths::Paths::new()
                .map_err(|error| anyhow::anyhow!("resolving app paths: {error}"))?;
            let socket = socket.unwrap_or_else(|| paths.socket_path());
            if sirius_audio_engine::daemon::is_running(&socket) {
                Ok(())
            } else {
                std::process::exit(1);
            }
        }
        Commands::Daemon { db, socket } => {
            let paths = sirius_audio_engine::paths::Paths::new()
                .map_err(|error| anyhow::anyhow!("resolving app paths: {error}"))?;
            let db = db.unwrap_or_else(|| paths.database_path());
            let socket = socket.unwrap_or_else(|| paths.socket_path());
            sirius_audio_engine::daemon::serve(&db, &socket)?;
            Ok(())
        }
        Commands::Mcp { socket } => sirius_audio_engine::mcp::run(socket),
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
            let (conn, db_path) = open_database(db)?;
            let art_dir = db_path
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("art");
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
                    let report = library::scan(&conn, &path, full, Some(&art_dir))?;
                    println!(
                        "scan {}: {} files, {} added, {} errors",
                        report.scan_id, report.files_seen, report.tracks_added, report.errors
                    );
                }
                LibraryCommands::Search {
                    query,
                    limit,
                    offset,
                } => {
                    let result = library::search(&conn, &query, limit, offset)?;
                    for track in &result.tracks {
                        println!(
                            "{}\t{}\t{}",
                            track.id,
                            [track.artist.as_deref(), track.title.as_deref()]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(" - "),
                            track.path
                        );
                    }
                    println!("{} result(s)", result.total);
                }
                LibraryCommands::Albums {
                    query,
                    limit,
                    offset,
                } => {
                    let result = library::albums(&conn, &query, limit, offset)?;
                    for album in &result.albums {
                        println!(
                            "{}\t{}\t{}",
                            album.album_artist, album.album, album.track_count
                        );
                    }
                    println!("{} album(s)", result.total);
                }
                LibraryCommands::Artists {
                    query,
                    limit,
                    offset,
                } => {
                    let result = library::artists(&conn, &query, limit, offset)?;
                    for artist in &result.artists {
                        println!("{}\t{}", artist.artist, artist.track_count);
                    }
                    println!("{} artist(s)", result.total);
                }
                LibraryCommands::Track { id } => match library::track(&conn, id)? {
                    Some(track) => println!(
                        "{}\t{}\t{}\t{}\t{} ms",
                        track.id,
                        track.artist.as_deref().unwrap_or(""),
                        track.title.as_deref().unwrap_or(""),
                        track.path,
                        track.duration_ms
                    ),
                    None => println!("track {id} not found"),
                },
            }
            Ok(())
        }
        Commands::Queue { db, command } => {
            let (conn, _) = open_database(db)?;
            match command {
                QueueCommands::Get => print_queue(&conn)?,
                QueueCommands::Add { tracks, position } => {
                    print_queue(&conn)?;
                    let ids = parse_ids(&tracks)?;
                    let state = sirius_audio_engine::queue::queue_add(&conn, &ids, position)?;
                    print_queue_result(&state);
                }
                QueueCommands::Remove { entries } => {
                    let ids = parse_ids(&entries)?;
                    let state = sirius_audio_engine::queue::queue_remove(&conn, &ids)?;
                    print_queue_result(&state);
                }
                QueueCommands::Reorder { entries } => {
                    let ids = parse_ids(&entries)?;
                    let state = sirius_audio_engine::queue::queue_reorder(&conn, &ids)?;
                    print_queue_result(&state);
                }
                QueueCommands::Clear => {
                    let state = sirius_audio_engine::queue::queue_clear(&conn)?;
                    print_queue_result(&state);
                }
                QueueCommands::Volume { value } => println!(
                    "volume {}",
                    sirius_audio_engine::queue::queue_set_volume(&conn, value)?
                ),
                QueueCommands::Repeat { mode } => println!(
                    "repeat {}",
                    sirius_audio_engine::queue::queue_set_repeat(&conn, &mode)?
                ),
                QueueCommands::Shuffle { enabled } => println!(
                    "shuffle {}",
                    sirius_audio_engine::queue::queue_set_shuffle(&conn, enabled)?
                ),
            }
            Ok(())
        }
        Commands::Playlist { db, command } => {
            let (conn, _) = open_database(db)?;
            match command {
                PlaylistCommands::List => {
                    for item in sirius_audio_engine::playlist::playlist_list(&conn)?.playlists {
                        println!("{}\t{}\t{}", item.id, item.name, item.count);
                    }
                }
                PlaylistCommands::Get { id } => print_playlist(&conn, id)?,
                PlaylistCommands::Create { name } => {
                    let created = sirius_audio_engine::playlist::playlist_create(&conn, &name)?;
                    println!("{}\t{}", created.id, created.name);
                }
                PlaylistCommands::Rename { id, name } => {
                    let renamed = sirius_audio_engine::playlist::playlist_rename(&conn, id, &name)?;
                    println!("{}\t{}", renamed.id, renamed.name);
                }
                PlaylistCommands::Delete { id } => println!(
                    "{}",
                    if sirius_audio_engine::playlist::playlist_delete(&conn, id)? {
                        "deleted"
                    } else {
                        "not found"
                    }
                ),
                PlaylistCommands::Add {
                    id,
                    tracks,
                    position,
                } => {
                    let ids = parse_ids(&tracks)?;
                    let playlist =
                        sirius_audio_engine::playlist::playlist_add(&conn, id, &ids, position)?;
                    print_playlist_result(&playlist);
                }
                PlaylistCommands::Remove { id, entries } => {
                    let ids = parse_ids(&entries)?;
                    let playlist = sirius_audio_engine::playlist::playlist_remove(&conn, id, &ids)?;
                    print_playlist_result(&playlist);
                }
                PlaylistCommands::Reorder { id, entries } => {
                    let ids = parse_ids(&entries)?;
                    let playlist =
                        sirius_audio_engine::playlist::playlist_reorder(&conn, id, &ids)?;
                    print_playlist_result(&playlist);
                }
                PlaylistCommands::Export {
                    id,
                    path,
                    absolute,
                    force,
                    skip_missing,
                } => {
                    let result = sirius_audio_engine::playlist::playlist_export(
                        &conn,
                        id,
                        &path,
                        !absolute,
                        force,
                        skip_missing,
                    )?;
                    println!(
                        "{}\t{} tracks\t{} missing",
                        result.path,
                        result.count,
                        result.missing.len()
                    );
                }
            }
            Ok(())
        }
    }
}

fn print_queue(conn: &rusqlite::Connection) -> anyhow::Result<()> {
    let state = sirius_audio_engine::queue::queue_get(conn)?;
    print_queue_result(&state);
    Ok(())
}

fn print_queue_result(state: &sirius_audio_protocol::queue::QueueGetResult) {
    for item in &state.items {
        println!("{}\t{}\t{}", item.position, item.entry_id, item.track.path);
    }
    println!("{} item(s), position {}", state.items.len(), state.position);
}

fn print_playlist(conn: &rusqlite::Connection, id: i64) -> anyhow::Result<()> {
    let playlist = sirius_audio_engine::playlist::playlist_get(conn, id)?;
    println!("{}\t{}", playlist.id, playlist.name);
    for entry in &playlist.entries {
        println!(
            "{}\t{}\t{}",
            entry.position, entry.entry_id, entry.track.path
        );
    }
    Ok(())
}

fn print_playlist_result(playlist: &sirius_audio_protocol::playlist::PlaylistGetResult) {
    println!("{}\t{}", playlist.id, playlist.name);
    for entry in &playlist.entries {
        println!(
            "{}\t{}\t{}",
            entry.position, entry.entry_id, entry.track.path
        );
    }
}

fn parse_ids(value: &str) -> anyhow::Result<Vec<i64>> {
    value
        .split(',')
        .map(|item| item.trim().parse::<i64>().map_err(Into::into))
        .collect()
}

fn open_database(path: Option<PathBuf>) -> anyhow::Result<(rusqlite::Connection, PathBuf)> {
    let path = match path {
        Some(path) => path,
        None => sirius_audio_engine::paths::Paths::new()
            .map_err(|error| anyhow::anyhow!("resolving app paths: {error}"))?
            .database_path(),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = sirius_audio_engine::db::open_and_migrate(&path)?;
    Ok((conn, path))
}
