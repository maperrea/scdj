//! Ids: UUIDs everywhere, so things can be created offline on several devices.

use uuid::Uuid;

/// Namespace for ids derived from SoundCloud ids (a fixed, random UUID).
const SOUNDCLOUD_NAMESPACE: Uuid = Uuid::from_u128(0x6f1c_2a4e_9b3d_4c55_8e21_7d0a_5b9c_3e14);

/// A new random, time-ordered id (UUID v7).
pub fn new_id() -> String {
    Uuid::now_v7().to_string()
}

/// The id of the track for a SoundCloud track id. Deterministic (UUID v5), so every
/// device gives the same SoundCloud track the same id and sync needs no id mapping.
pub fn track_id_for_soundcloud(sc_track_id: u64) -> String {
    Uuid::new_v5(
        &SOUNDCLOUD_NAMESPACE,
        format!("soundcloud:track:{sc_track_id}").as_bytes(),
    )
    .to_string()
}

/// The ids of the tracks for SoundCloud track ids, in the same order.
pub fn track_ids_for_soundcloud(sc_track_ids: &[u64]) -> Vec<String> {
    sc_track_ids
        .iter()
        .map(|id| track_id_for_soundcloud(*id))
        .collect()
}

/// The id of the mirror of a SoundCloud playlist (deterministic, like track ids).
pub fn playlist_id_for_soundcloud(sc_playlist_id: u64) -> String {
    Uuid::new_v5(
        &SOUNDCLOUD_NAMESPACE,
        format!("soundcloud:playlist:{sc_playlist_id}").as_bytes(),
    )
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soundcloud_ids_are_pinned() {
        // Existing libraries hold these ids; a change would orphan their data.
        assert_eq!(
            track_id_for_soundcloud(201247503),
            "dda401a1-470a-5c50-ade9-ba5be48abf9c"
        );
        assert_eq!(
            playlist_id_for_soundcloud(201247503),
            "bd80542d-8059-5f38-a120-84a828f9d110"
        );
    }
}
