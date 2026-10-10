//! Made-up library data for tests, benchmarks, and development (PLAN.md Phase 1 exit
//! criterion: a library table with 50k rows). Fake tracks use SoundCloud ids from
//! 10^12 upwards, far above real ones, and link to `soundcloud.com/scdj-fake/…`.

use crate::model::ScTrackData;

pub const FAKE_ID_BASE: u64 = 1_000_000_000_000;

// Made-up artist names, so fake tracks are never mistaken for real releases.
const ARTISTS: &[&str] = &[
    "Nachtwerk",
    "Low Orbit",
    "Mira Vossen",
    "Concrete Choir",
    "Pale Signal",
    "Ostkreuz Unit",
    "Halbton",
    "Rhea Static",
    "Tunnelvision",
    "Kade Morrow",
    "Null Frequency",
    "Vela Drum",
    "Second Shift",
    "Iron Bloom",
    "Sora Kei",
];
const WORDS: &[&str] = &[
    "Dark",
    "Pulse",
    "Warehouse",
    "Midnight",
    "Acid",
    "Rave",
    "Signal",
    "Tunnel",
    "Concrete",
    "Echo",
    "Machine",
    "Ritual",
    "Static",
    "Vortex",
    "Neon",
    "Shadow",
    "Drift",
    "Circuit",
    "Haze",
    "Bunker",
];
const MIXES: &[&str] = &[
    "Original Mix",
    "Extended Mix",
    "Dub",
    "Remix",
    "Edit",
    "VIP",
];
const GENRES: &[&str] = &[
    "Techno",
    "Hard Techno",
    "House",
    "Tech House",
    "Trance",
    "Electro",
    "Minimal",
    "",
];

/// `count` deterministic fake tracks (the same `seed` always gives the same tracks).
pub fn fake_sc_tracks(count: usize, seed: u64) -> Vec<ScTrackData> {
    let mut rng = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut next = move |n: usize| {
        // xorshift64*
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        (rng.wrapping_mul(0x2545F4914F6CDD1D) >> 33) as usize % n
    };
    (0..count)
        .map(|i| {
            let artist = ARTISTS[next(ARTISTS.len())];
            let title = format!(
                "{} {} ({})",
                WORDS[next(WORDS.len())],
                WORDS[next(WORDS.len())],
                MIXES[next(MIXES.len())]
            );
            let genre = GENRES[next(GENRES.len())];
            let id = FAKE_ID_BASE + seed * 10_000_000 + i as u64;
            ScTrackData {
                sc_track_id: id,
                available: true,
                permalink_url: Some(format!("https://soundcloud.com/scdj-fake/track-{id}")),
                user_id: Some(FAKE_ID_BASE + next(ARTISTS.len()) as u64),
                user_name: Some(artist.to_string()),
                title: Some(title),
                artist: Some(artist.to_string()),
                genre: (!genre.is_empty()).then(|| genre.to_string()),
                bpm: (next(3) > 0).then(|| 120.0 + next(30) as f64),
                duration_ms: Some(180_000 + next(300_000) as u64),
                policy: Some(if next(10) == 0 { "SNIP" } else { "ALLOW" }.to_string()),
                streamable: Some(true),
                downloadable: Some(next(8) == 0),
                ..ScTrackData::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_unique() {
        let a = fake_sc_tracks(500, 1);
        assert_eq!(a, fake_sc_tracks(500, 1));
        assert_ne!(a, fake_sc_tracks(500, 2));
        let mut ids: Vec<_> = a.iter().map(|t| t.sc_track_id).collect();
        ids.dedup();
        assert_eq!(ids.len(), 500);
        assert!(
            a.iter()
                .all(|t| t.sc_track_id >= FAKE_ID_BASE && t.title.is_some())
        );
    }
}
