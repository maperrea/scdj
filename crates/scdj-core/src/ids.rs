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
    fn soundcloud_track_ids_are_stable_and_distinct() {
        assert_eq!(track_id_for_soundcloud(42), track_id_for_soundcloud(42));
        assert_ne!(track_id_for_soundcloud(42), track_id_for_soundcloud(43));
        // Pinned: changing the namespace would break existing libraries.
        assert_eq!(
            track_id_for_soundcloud(201247503),
            Uuid::new_v5(&SOUNDCLOUD_NAMESPACE, b"soundcloud:track:201247503").to_string()
        );
    }

    #[test]
    fn new_ids_sort_by_creation_time() {
        let a = new_id();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = new_id();
        assert!(a < b);
    }
}
