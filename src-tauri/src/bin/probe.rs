use musicdownload_lib::sources::{self, Ctx};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let source = args.get(1).cloned().unwrap_or_else(|| "KuwoMusicClient".to_string());
    let keyword = args.get(2).cloned().unwrap_or_else(|| "周杰伦".to_string());
    let limit: usize = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(5);
    let mode = args.get(4).cloned().unwrap_or_else(|| "search".to_string());

    let ctx = Ctx { limit };
    let result = if mode == "playlist" {
        sources::parse_playlist(&source, &ctx, &keyword).await
    } else {
        sources::search(&source, &ctx, &keyword).await
    };
    match result {
        Ok(songs) => {
            println!("{} => {} songs", source, songs.len());
            for (i, s) in songs.iter().enumerate() {
                println!(
                    "{:>2}. [{}] {} - {} | {} | {} | {} | cover={} | id={}",
                    i + 1,
                    s.ext,
                    s.song_name,
                    s.singers,
                    s.album,
                    s.file_size,
                    s.duration,
                    s.cover_url.as_deref().unwrap_or("-"),
                    s.identifier
                );
                println!("    url: {}", s.download_url);
                println!(
                    "    lyric: {} chars",
                    s.lyric.as_deref().map(|l| l.chars().count()).unwrap_or(0)
                );
            }
            if mode == "download" {
                if let Some(first) = songs.first() {
                    let dir = std::env::temp_dir().join("musicdownload_probe");
                    let _ = std::fs::create_dir_all(&dir);
                    match musicdownload_lib::commands::save_song(first, &dir).await {
                        Ok(path) => {
                            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                            println!("downloaded => {} ({} bytes)", path.display(), size);
                        }
                        Err(err) => println!("download failed: {:#}", err),
                    }
                }
            }
        }
        Err(err) => {
            eprintln!("{} failed: {:#}", source, err);
            std::process::exit(1);
        }
    }
}
