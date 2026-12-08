use esphome_native_api::esphomeapi::EspHomeApi;
use esphome_native_api::parser::ProtoMessage;
use esphome_native_api::proto::{
    CoverCommandRequest, CoverStateResponse, DisconnectRequest, ListEntitiesCoverResponse,
    ListEntitiesDoneResponse, ListEntitiesRequest, SubscribeStatesRequest,
};
use tokio::net::TcpStream;
use tokio::time::{timeout, Duration};

#[derive(Clone, Debug)]
pub struct DiscoveredCover {
    pub name: String, pub object_id: String, pub key: u32,
    pub supports_position: bool, pub supports_stop: bool,
}
fn api_client() -> Result<EspHomeApi, String> {
    EspHomeApi::builder().name("Velux Control Android".to_string()).build()
        .map_err(|e| format!("ESPHome API-klient kunne ikke oprettes: {e}"))
}
async fn connect(host: &str, port: u16) -> Result<esphome_native_api::Connection, String> {
    let address = format!("{host}:{port}");
    let stream = TcpStream::connect(&address).await.map_err(|e| format!("TCP-forbindelse til {address} fejlede: {e}"))?;
    api_client()?.start(stream).await.map_err(|e| format!("ESPHome API-handshake fejlede: {e}"))
}
pub async fn discover_covers(host: &str, port: u16) -> Result<Vec<DiscoveredCover>, String> {
    let connection = connect(host, port).await?;
    let tx = connection.sender(); let mut rx = connection.receiver();
    tx.send(ProtoMessage::ListEntitiesRequest(ListEntitiesRequest {})).await
        .map_err(|e| format!("Kunne ikke bede ESP32 om enhedslisten: {e}"))?;
    let mut covers = Vec::new();
    let result = timeout(Duration::from_secs(6), async {
        loop {
            match rx.recv().await {
                Ok(ProtoMessage::ListEntitiesCoverResponse(item)) => covers.push(DiscoveredCover {
                    name: item.name, object_id: item.object_id, key: item.key,
                    supports_position: item.supports_position, supports_stop: item.supports_stop,
                }),
                Ok(ProtoMessage::ListEntitiesDoneResponse(_)) => break,
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    }).await;
    let _ = tx.send(ProtoMessage::DisconnectRequest(DisconnectRequest { reason: 0 })).await;
    if result.is_err() { return Err("Tidsfristen udløb, mens ESP32 sendte enhedslisten".into()); }
    Ok(covers)
}
#[derive(Clone, Copy, Debug)]
pub enum CoverAction { Open, Close, Stop, Position(u8) }
pub async fn control_cover(host: &str, port: u16, key: u32, action: CoverAction) -> Result<Option<u8>, String> {
    let connection = connect(host, port).await?;
    let tx = connection.sender(); let mut rx = connection.receiver();
    tx.send(ProtoMessage::SubscribeStatesRequest(SubscribeStatesRequest {})).await
        .map_err(|e| format!("Kunne ikke abonnere på gardinstatus: {e}"))?;
    let mut command = CoverCommandRequest { key, ..Default::default() };
    match action {
        CoverAction::Open => { command.has_position = true; command.position = 1.0; }
        CoverAction::Close => { command.has_position = true; command.position = 0.0; }
        CoverAction::Stop => command.stop = true,
        CoverAction::Position(v) => { command.has_position = true; command.position = v.min(100) as f32 / 100.0; }
    }
    tx.send(ProtoMessage::CoverCommandRequest(command)).await
        .map_err(|e| format!("ESPHome afviste gardinkommandoen: {e}"))?;
    let state = timeout(Duration::from_secs(3), async {
        loop {
            match rx.recv().await {
                Ok(ProtoMessage::CoverStateResponse(CoverStateResponse { key: k, position, .. })) if k == key =>
                    return Some((position.clamp(0.0, 1.0) * 100.0).round() as u8),
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    }).await.unwrap_or(None);
    let _ = tx.send(ProtoMessage::DisconnectRequest(DisconnectRequest { reason: 0 })).await;
    Ok(state)
}
