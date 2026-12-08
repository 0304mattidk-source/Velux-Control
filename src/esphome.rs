use esphome_native_api::esphomeapi::EspHomeApi;
use esphome_native_api::parser::ProtoMessage;
use esphome_native_api::proto::{
    AuthenticationRequest, AuthenticationResponse, CoverCommandRequest, CoverStateResponse,
    DeviceInfoRequest, DeviceInfoResponse, DisconnectRequest, ListEntitiesCoverResponse,
    ListEntitiesDoneResponse, ListEntitiesRequest, SubscribeStatesRequest,
};
use tokio::net::TcpStream;
use tokio::io::AsyncWriteExt;
use prost::Message;
use tokio::time::{timeout, Duration};

#[derive(Clone, Debug)]
pub struct DiscoveredCover {
    pub name: String, pub object_id: String, pub key: u32,
    pub supports_position: bool, pub supports_stop: bool,
}
fn write_varint(mut value: u32, out: &mut Vec<u8>) {
    while value >= 0x80 { out.push((value as u8) | 0x80); value >>= 7; }
    out.push(value as u8);
}

fn api_client() -> Result<EspHomeApi, String> {
    EspHomeApi::builder().name("Velux Control Android".to_string()).build()
        .map_err(|e| format!("ESPHome API-klient kunne ikke oprettes: {e}"))
}
async fn connect(host: &str, port: u16) -> Result<(esphome_native_api::Connection, tokio::sync::broadcast::Receiver<ProtoMessage>), String> {
    let address = format!("{host}:{port}");
    let mut stream = TcpStream::connect(&address).await.map_err(|e| format!("TCP-forbindelse til {address} fejlede: {e}"))?;

    // ESPHome's plaintext native API is client-initiated: the client must send
    // the 0x00 marker + HelloRequest before the server sends anything.
    // esphome-native-api 3.0.0 currently waits for a server preamble first,
    // which deadlocks against ESPHome 2026.11.x (server waits for HelloRequest).
    // Send the initial plaintext HelloRequest ourselves, then hand the stream
    // to the crate so it can frame and route all subsequent messages.
    let hello = esphome_native_api::proto::HelloRequest {
        client_info: "Velux Control Android".to_string(),
        api_version_major: 1,
        api_version_minor: 10,
        outgoing_connection_target: false,
    };
    let payload = hello.encode_to_vec();
    let mut frame = Vec::with_capacity(payload.len() + 8);
    frame.push(0x00); // plaintext indicator
    write_varint(payload.len() as u32, &mut frame);
    write_varint(1, &mut frame); // HelloRequest message type
    frame.extend_from_slice(&payload);
    stream.write_all(&frame).await
        .map_err(|e| format!("Kunne ikke sende ESPHome HelloRequest: {e}"))?;
    stream.flush().await
        .map_err(|e| format!("Kunne ikke færdiggøre ESPHome HelloRequest: {e}"))?;

    let connection = api_client()?.start(stream).await.map_err(|e| format!("ESPHome API-handshake fejlede: {e}"))?;
    let connection = api_client()?.start(stream).await.map_err(|e| format!("ESPHome API-handshake fejlede: {e}"))?;
    let tx = connection.sender();
    let mut rx = connection.receiver();

    // Complete ESPHome's mandatory post-Hello exchange before entity requests.
    // The HelloResponse can arrive before receiver() is subscribed, so we do
    // not wait for it here; TCP ordering guarantees it precedes these replies.
    tx.send(ProtoMessage::AuthenticationRequest(AuthenticationRequest { password: String::new() })).await
        .map_err(|e| format!("Kunne ikke sende ESPHome AuthenticationRequest: {e}"))?;
    timeout(Duration::from_secs(5), async {
        loop {
            match rx.recv().await {
                Ok(ProtoMessage::AuthenticationResponse(AuthenticationResponse { invalid_password })) => {
                    if invalid_password { return Err("ESP32 afviste den tomme API-adgangskode".to_string()); }
                    return Ok(());
                }
                Ok(_) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return Err("ESP32 lukkede forbindelsen under godkendelse".to_string()),
            }
        }
    }).await.map_err(|_| "Timeout under ESPHome-godkendelse".to_string())??;

    tx.send(ProtoMessage::DeviceInfoRequest(DeviceInfoRequest {})).await
        .map_err(|e| format!("Kunne ikke hente ESP32-enhedsinfo: {e}"))?;
    timeout(Duration::from_secs(5), async {
        loop {
            match rx.recv().await {
                Ok(ProtoMessage::DeviceInfoResponse(DeviceInfoResponse { .. })) => return Ok(()),
                Ok(_) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return Err("ESP32 lukkede forbindelsen under enhedsinfo".to_string()),
            }
        }
    }).await.map_err(|_| "Timeout ved hentning af ESP32-enhedsinfo".to_string())??;

    Ok((connection, rx))
}
pub async fn discover_covers(host: &str, port: u16) -> Result<Vec<DiscoveredCover>, String> {
    let (connection, mut rx) = connect(host, port).await?;
    let tx = connection.sender();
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
