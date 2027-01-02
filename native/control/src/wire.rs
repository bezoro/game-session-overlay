use super::{
    now,
    peer::{self, Account},
    reply, Command,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    future::Future,
    io,
    os::windows::io::OwnedHandle,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::NamedPipeServer,
    sync::Semaphore,
    time::timeout,
};

const VERSION: u8 = 1;
const REQUEST_LIMIT: usize = 16 * 1024;
const REPLY_LIMIT: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    version: u8,
    id: String,
    expires: u64,
}

/// The GUI may retain this observation through UI and worker handoffs.
/// A queued operation loses its authority on timeout, disconnect or peer exit.
pub struct Client {
    pub id: String,
    pub expires: u64,
    pipe: Weak<NamedPipeServer>,
    process: OwnedHandle,
    until: Instant,
}

impl Client {
    pub fn present(&self) -> bool {
        Instant::now() < self.until
            && now() < self.expires
            && self
                .pipe
                .upgrade()
                .is_some_and(|pipe| peer::alive(&pipe, &self.process))
    }
}

fn encode(value: &impl Serialize, max: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; 4];
    serde_json::to_writer(&mut bytes, value)?;
    let len = bytes.len() - 4;
    if len > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    bytes[..4].copy_from_slice(&(len as u32).to_le_bytes());
    Ok(bytes)
}

async fn read<T: DeserializeOwned>(
    stream: &mut (impl AsyncRead + Unpin),
    max: usize,
) -> io::Result<T> {
    let len = stream.read_u32_le().await? as usize;
    if !(1..=max).contains(&len) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    serde_json::from_slice(&bytes).map_err(Into::into)
}

/// Send once. When delivery is uncertain, return the server-issued receipt
/// ID so callers can observe the result without repeating the action.
pub async fn call(command: Command) -> Value {
    let Ok((mut stream, _server)) = Account::current().and_then(|user| user.connect()) else {
        return reply(
            "Unavailable",
            "No standard native overlay with automation enabled in this logon.",
        );
    };
    let Ok(bytes) = encode(&command, REQUEST_LIMIT) else {
        return reply("Rejected", "Request exceeds the local size limit.");
    };
    let ticket = match timeout(Duration::from_secs(2), read::<Ticket>(&mut stream, 512)).await {
        Ok(Ok(ticket)) if ticket.version == VERSION && ticket.expires > now() => ticket,
        _ => return reply("Unavailable", "No valid host handshake."),
    };
    let exchange = async {
        stream.write_all(&bytes).await?;
        let result = read::<Value>(&mut stream, REPLY_LIMIT).await?;
        let _ = stream.write_u8(1).await;
        io::Result::Ok(result)
    };
    match timeout(TIMEOUT, exchange).await {
        Ok(Ok(value)) if value["Outcome"].is_string() => value,
        _ => {
            let mut result = reply(
                "Unknown",
                "Response unavailable. Check the receipt before another action.",
            );
            result["Dispatched"] = Value::Null;
            result["RequestId"] = ticket.id.into();
            result
        }
    }
}

type Handler<F> = fn(Command, Arc<Client>) -> F;

/// Hold an idle instance at all times to keep ownership of this local name.
/// Four slots leave room for cancellation and status during a command.
pub async fn serve<F>(handler: Handler<F>) -> io::Result<()>
where
    F: Future<Output = Value> + Send + 'static,
{
    let account = Arc::new(Account::current()?);
    let slots = Arc::new(Semaphore::new(4));
    let mut pipe = account.listen(true)?;
    loop {
        let permit = slots
            .clone()
            .acquire_owned()
            .await
            .map_err(io::Error::other)?;
        pipe.connect().await?;
        let connected = pipe;
        pipe = account.listen(false)?;
        let owner = account.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = timeout(TIMEOUT, exchange(connected, owner, handler)).await;
        });
    }
}

async fn exchange<F: Future<Output = Value>>(
    mut pipe: NamedPipeServer,
    account: Arc<Account>,
    handler: Handler<F>,
) -> io::Result<()> {
    let process = account.authenticate(&pipe)?;
    let id = windows_core::GUID::new().map_err(io::Error::other)?;
    let ticket = Ticket {
        version: VERSION,
        id: format!("{:032x}", id.to_u128()),
        expires: now() + 5000,
    };
    let until = Instant::now() + Duration::from_secs(5);
    pipe.write_all(&encode(&ticket, 512)?).await?;
    let command = read::<Command>(&mut pipe, REQUEST_LIMIT).await?;
    let pipe = Arc::new(pipe);
    let client = Arc::new(Client {
        id: ticket.id,
        expires: ticket.expires,
        pipe: Arc::downgrade(&pipe),
        process,
        until,
    });
    if !client.present() {
        return Ok(());
    }
    let response = handler(command, client).await;
    let bytes = encode(&response, REPLY_LIMIT).or_else(|_| {
        encode(
            &reply("Unavailable", "Response exceeds the local size limit."),
            REPLY_LIMIT,
        )
    })?;
    let mut rest = &bytes[..];
    while !rest.is_empty() {
        pipe.writable().await?;
        match pipe.try_write(rest) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => rest = &rest[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            Err(e) => return Err(e),
        }
    }
    // Keep the server handle alive until the client reads the receipt.
    pipe.readable().await?;
    Ok(())
}
