use fluxio_core::{CommitId, ReadError, Signature, Timestamp};

pub fn backend(err: impl std::error::Error + Send + Sync + 'static) -> ReadError {
    ReadError::Backend(Box::new(err))
}

pub fn commit_id(id: impl Into<gix::ObjectId>) -> CommitId {
    CommitId::new(id.into().to_hex().to_string())
}

pub fn object_id(id: &CommitId) -> Option<gix::ObjectId> {
    gix::ObjectId::from_hex(id.as_str().as_bytes()).ok()
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn signature(sig: gix::actor::SignatureRef<'_>) -> Result<Signature, ReadError> {
    let time = sig.time().map_err(backend)?;
    Ok(Signature {
        name: text(sig.name),
        email: text(sig.email),
        time: Timestamp {
            seconds: time.seconds,
            offset_minutes: time.offset / 60,
        },
    })
}
