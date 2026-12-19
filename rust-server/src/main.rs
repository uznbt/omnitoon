use toonamora::{CoreConfig, init, run, start_background_tasks};

#[tokio::main]
async fn main() {
    if let Err(err) = init(CoreConfig::from_env()) {
        eprintln!("[TOONAMORA] {err}");
        std::process::exit(1);
    }
    start_background_tasks();

    let host = std::env::var("MANGATERMUX_HOST")
        .or_else(|_| std::env::var("TOONAMORA_HOST"))
        .unwrap_or_else(|_| "127.0.0.1".to_string());
    let port = std::env::var("PORT")
        .or_else(|_| std::env::var("TOONAMORA_PORT"))
        .or_else(|_| std::env::var("MANGATERMUX_PORT"))
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(8080);
    let addr = format!("{host}:{port}");

    if let Err(err) = run(&addr).await {
        eprintln!("[TOONAMORA] {err}");
        std::process::exit(1);
    }
}
