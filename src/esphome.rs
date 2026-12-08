use esphome_native_api::esphomeapi::EspHomeApi;
use tokio::net::TcpStream;

/// Opens a TCP connection and performs the ESPHome Native API handshake.
/// The crate detects plaintext vs Noise-encrypted framing automatically.
/// The current user's ESPHome YAML has no API encryption key configured.
pub async fn connect_and_monitor<F>(
    host: &str,
    port: u16,
    on_connected: F,
) -> Result<(), String>
where
    F: FnOnce() + Send + 'static,
{
    let address = format!("{host}:{port}");
    let stream = TcpStream::connect(&address)
        .await
        .map_err(|e| format!("TCP-forbindelse til {address} fejlede: {e}"))?;

    let api = EspHomeApi::builder()
        .name("Velux Control Android".to_string())
        .build()
        .map_err(|e| format!("ESPHome API-klient kunne ikke oprettes: {e}"))?;

    let connection = api.start(stream)
        .await
        .map_err(|e| format!("ESPHome API-handshake fejlede: {e}"))?;

    let mut receiver = connection.receiver();
    on_connected();

    loop {
        match receiver.recv().await {
            Ok(message) => eprintln!("ESPHome API received: {message:?}"),
            Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                eprintln!("ESPHome API receiver lagged; skipped {skipped} messages");
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                return Err("ESPHome API-forbindelsen blev lukket".to_string());
            }
        }
    }
}
