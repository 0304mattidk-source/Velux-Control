use prost::Message;
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpStream, time::{timeout, Duration}};

use esphome_native_api::proto::{
    CoverCommandRequest, CoverStateResponse, DeviceInfoRequest, DeviceInfoResponse,
    HelloRequest, HelloResponse, ListEntitiesRequest, ListEntitiesCoverResponse,
    ListEntitiesDoneResponse, SubscribeStatesRequest, DisconnectRequest,
};

#[derive(Clone, Debug)]
pub struct DiscoveredCover {
    pub name: String,
    pub object_id: String,
    pub key: u32,
    pub supports_position: bool,
    pub supports_stop: bool,
}

fn put_varint(mut value: u32, out: &mut Vec<u8>) {
    while value >= 0x80 { out.push((value as u8) | 0x80); value >>= 7; }
    out.push(value as u8);
}
async fn send_message<M: Message>(stream: &mut TcpStream, id: u32, message: &M) -> Result<(), String> {
    let payload = message.encode_to_vec();
    let mut frame = Vec::with_capacity(payload.len() + 6);
    frame.push(0x00);
    put_varint(payload.len() as u32, &mut frame); // Payload size excludes message type
    put_varint(id, &mut frame); // Message type is a separate varint
    frame.extend_from_slice(&payload);
    stream.write_all(&frame).await.map_err(|e| format!("Kunne ikke sende ESPHome-besked: {e}"))?;
    stream.flush().await.map_err(|e| format!("Kunne ikke sende ESPHome-besked: {e}"))
}
async fn read_varint(stream: &mut TcpStream) -> Result<usize, String> {
    let mut value = 0usize;
    for shift in (0..35).step_by(7) {
        let b = stream.read_u8().await.map_err(|e| format!("Forbindelsen blev lukket under ESPHome-svar: {e}"))?;
        value |= ((b & 0x7f) as usize) << shift;
        if b & 0x80 == 0 { return Ok(value); }
    }
    Err("Ugyldig ESPHome-længde (varint for lang)".into())
}
async fn read_message(stream: &mut TcpStream) -> Result<(u8, Vec<u8>), String> {
    let marker = timeout(Duration::from_secs(8), stream.read_u8()).await
        .map_err(|_| "Timeout: ESP32 sendte ikke svar på ESPHome-protokollen.".to_string())?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                "ESP32 lukkede forbindelsen, før et ESPHome-svar blev modtaget. Kontrollér API-porten og ESPHome Native API.".to_string()
            } else {
                format!("Kunne ikke læse ESPHome-protokolmarkør: {e}")
            }
        })?;
    if marker != 0 {
        return Err(format!("ESP32 svarede med protokolmarkør 0x{marker:02X}. Appen understøtter endnu kun ukrypteret ESPHome API; hvis API-kryptering er aktiveret, kræves Noise-kryptering og API-nøglen."));
    }

    // Plaintext frame: indicator, payload-size varint, message-type varint, payload.
    let len = timeout(Duration::from_secs(8), read_varint(stream)).await
        .map_err(|_| "Timeout ved læsning af ESPHome-pakkelængde.".to_string())??;
    if len > 8 * 1024 * 1024 {
        return Err(format!("Ugyldig ESPHome-pakkelængde: {len}"));
    }
    let id = timeout(Duration::from_secs(8), read_varint(stream)).await
        .map_err(|_| "Timeout ved læsning af ESPHome-beskedtype.".to_string())??;
    if id > u8::MAX as usize {
        return Err(format!("ESPHome-beskedtypen understøttes ikke: {id}"));
    }
    let mut payload = vec![0u8; len];
    timeout(Duration::from_secs(8), stream.read_exact(&mut payload)).await
        .map_err(|_| "Timeout ved læsning af ESPHome-beskedens indhold.".to_string())?
        .map_err(|e| format!("Kunne ikke læse ESPHome-beskedens indhold: {e}"))?;
    Ok((id as u8, payload))
}
async fn connect(host: &str, port: u16) -> Result<TcpStream, String> {
    let address = format!("{host}:{port}");
    let mut stream = timeout(Duration::from_secs(5), TcpStream::connect(&address)).await
        .map_err(|_| format!("Timeout ved forbindelse til {address}"))?
        .map_err(|e| format!("TCP-forbindelse til {address} fejlede: {e}"))?;

    // ESPHome Native API client sequence: send preamble + HelloRequest first.
    send_message(&mut stream, 1, &HelloRequest {
        client_info: "Velux Control Android".into(),
        api_version_major: 1,
        api_version_minor: 10,
        outgoing_connection_target: false,
    }).await?;

    let (id, payload) = read_message(&mut stream).await
        .map_err(|e| format!("ESPHome Hello-handshake fejlede: {e}"))?;
    if id != 2 { return Err(format!("Forventede HelloResponse (type 2), men ESP32 sendte type {id}.")); }
    let hello = HelloResponse::decode(payload.as_slice()).map_err(|e| format!("Kunne ikke læse HelloResponse: {e}"))?;
    if hello.api_version_major != 1 { return Err(format!("ESPHome API-version understøttes ikke: {}.{}", hello.api_version_major, hello.api_version_minor)); }

    send_message(&mut stream, 9, &DeviceInfoRequest {}).await?;
    loop {
        let (id, payload) = read_message(&mut stream).await
            .map_err(|e| format!("ESPHome svarede ikke på DeviceInfoRequest: {e}"))?;
        if id == 10 {
            let _info = DeviceInfoResponse::decode(payload.as_slice()).map_err(|e| format!("Kunne ikke læse DeviceInfoResponse: {e}"))?;
            break;
        }
        if id == 5 { return Err("ESP32 afbrød forbindelsen under enhedsoplysninger.".into()); }
    }
    Ok(stream)
}
pub async fn discover_covers(host: &str, port: u16) -> Result<Vec<DiscoveredCover>, String> {
    let mut stream = connect(host, port).await?;
    send_message(&mut stream, 11, &ListEntitiesRequest {}).await?;
    let mut covers = Vec::new();
    let result = timeout(Duration::from_secs(10), async {
        loop {
            let (id, payload) = read_message(&mut stream).await?;
            match id {
                13 => {
                    let item = ListEntitiesCoverResponse::decode(payload.as_slice()).map_err(|e| format!("Kunne ikke læse cover-enhed: {e}"))?;
                    covers.push(DiscoveredCover { name: item.name, object_id: item.object_id, key: item.key, supports_position: item.supports_position, supports_stop: item.supports_stop });
                }
                19 => return Ok::<(), String>(()),
                5 => return Err("ESP32 afbrød forbindelsen før enhedslisten var færdig.".into()),
                _ => {}
            }
        }
    }).await.map_err(|_| "Timeout mens ESP32 sendte enhedslisten.".to_string())?;
    let _ = send_message(&mut stream, 5, &DisconnectRequest { reason: 0 }).await;
    result?;
    Ok(covers)
}
#[derive(Clone, Copy, Debug)]
pub enum CoverAction { Open, Close, Stop, Position(u8) }
pub async fn control_cover(host: &str, port: u16, key: u32, action: CoverAction) -> Result<Option<u8>, String> {
    let mut stream = connect(host, port).await?;
    send_message(&mut stream, 20, &SubscribeStatesRequest {}).await?;

    // ESPHome sends the current state immediately after subscription. Drain that
    // initial snapshot before issuing the command so it cannot be mistaken for
    // the result of the new action.
    timeout(Duration::from_secs(4), async {
        loop {
            let (id, payload) = read_message(&mut stream).await?;
            if id == 22 {
                let state = CoverStateResponse::decode(payload.as_slice())
                    .map_err(|e| format!("Kunne ikke læse indledende gardinstatus: {e}"))?;
                if state.key == key { return Ok::<(), String>(()); }
            }
            if id == 5 { return Err("ESP32 afbrød forbindelsen før gardinstatus blev modtaget.".into()); }
        }
    }).await.map_err(|_| "Timeout: modtog ikke gardinets startstatus fra ESP32.".to_string())??;

    let mut command = CoverCommandRequest { key, ..Default::default() };
    match action {
        CoverAction::Open => { command.has_position = true; command.position = 1.0; }
        CoverAction::Close => { command.has_position = true; command.position = 0.0; }
        CoverAction::Stop => command.stop = true,
        CoverAction::Position(v) => { command.has_position = true; command.position = v.min(100) as f32 / 100.0; }
    }
    send_message(&mut stream, 30, &command).await?;
    let state = timeout(Duration::from_secs(4), async {
        loop {
            let (id, payload) = read_message(&mut stream).await?;
            if id == 22 {
                let state = CoverStateResponse::decode(payload.as_slice()).map_err(|e| format!("Kunne ikke læse gardinstatus: {e}"))?;
                if state.key == key { return Ok::<Option<u8>, String>(Some((state.position.clamp(0.0, 1.0) * 100.0).round() as u8)); }
            }
            if id == 5 { return Ok(None); }
        }
    }).await.unwrap_or_else(|_| Ok(None))?;
    let _ = send_message(&mut stream, 5, &DisconnectRequest { reason: 0 }).await;
    Ok(state)
}
