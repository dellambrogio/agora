//! cargo run -p agora-core --example download -- <asset id>   (ids: see assets::CATALOG)
use agora_core::assets::{self, Paths};

#[tokio::main]
async fn main() {
    let id = std::env::args().nth(1).expect("asset id");
    let asset = assets::find(&id).expect("unknown asset id");
    let paths = Paths::default_for_user().expect("data folder");
    println!("{} ({} MB) → {}", asset.label, asset.size / 1_000_000, paths.asset(asset).display());
    let mut last = 0;
    paths
        .download(asset, |done, total| {
            let pct = done * 100 / total.max(1);
            if pct >= last + 20 {
                last = pct;
                println!("{pct}%");
            }
        })
        .await
        .expect("download");
    println!("installed: {}", paths.is_installed(asset));
}
