//! L'habillage des cartes (la carte de la campagne et celle du combat) : un par groupe de genres, que la page dessine
//! avec ses couleurs et sa police. Le joueur peut en imposer un dans les Réglages ; sinon, c'est celui du genre.

/// Les habillages : clé, nom affiché.
pub const HABILLAGES: [(&str, &str); 5] = [
    ("neon", "Néon"),
    ("parchemin", "Parchemin"),
    ("gothique", "Gothique"),
    ("etat-major", "État-major"),
    ("rouille", "Rouille"),
];
/// L'habillage d'un genre inconnu.
pub const PAR_DEFAUT: &str = "neon";
/// L'habillage de chaque genre de [`crate::bibliotheque::GENRES`].
pub const DU_GENRE: [(&str, &str); 8] = [
    ("Cyberpunk", "neon"),
    ("Science-fiction", "neon"),
    ("Fantasy", "parchemin"),
    ("Dark fantasy", "gothique"),
    ("Horreur", "gothique"),
    ("Militaire", "etat-major"),
    ("Contemporain", "etat-major"),
    ("Post-apo", "rouille"),
];

/// L'habillage d'un genre ; Néon pour un genre inconnu.
pub fn du_genre(genre: Option<&str>) -> &'static str {
    let genre = genre.unwrap_or("");
    DU_GENRE
        .iter()
        .find(|(g, _)| *g == genre)
        .map_or(PAR_DEFAUT, |(_, h)| *h)
}

/// Le nom affiché d'un habillage (« État-major » pour `etat-major`).
pub fn nom(habillage: &str) -> Option<&'static str> {
    HABILLAGES.iter().find(|(h, _)| *h == habillage).map(|(_, n)| *n)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::bibliotheque::GENRES;

    #[test]
    fn chaque_genre_a_son_habillage_parmi_les_habillages() {
        // l'assertion du module Python
        let genres: BTreeSet<&str> = DU_GENRE.iter().map(|(g, _)| *g).collect();
        assert_eq!(genres, GENRES.into_iter().collect());
        assert!(DU_GENRE.iter().all(|(_, h)| nom(h).is_some()));
    }

    #[test]
    fn chaque_genre_a_un_habillage_connu() {
        assert!(GENRES.iter().all(|g| nom(du_genre(Some(g))).is_some()));
        let servis: BTreeSet<&str> = DU_GENRE.iter().map(|(_, h)| *h).collect();
        let tous: BTreeSet<&str> = HABILLAGES.iter().map(|(h, _)| *h).collect();
        assert_eq!(servis, tous); // chacun sert au moins une fois
    }

    #[test]
    fn les_groupes_retenus() {
        for (genre, habillage) in [
            ("Cyberpunk", "neon"),
            ("Science-fiction", "neon"),
            ("Fantasy", "parchemin"),
            ("Dark fantasy", "gothique"),
            ("Horreur", "gothique"),
            ("Militaire", "etat-major"),
            ("Contemporain", "etat-major"),
            ("Post-apo", "rouille"),
        ] {
            assert_eq!(du_genre(Some(genre)), habillage, "{genre}");
        }
    }

    #[test]
    fn un_genre_inconnu_prend_neon() {
        assert_eq!(du_genre(Some("Western")), "neon");
        assert_eq!(du_genre(None), "neon");
        assert_eq!(nom("etat-major"), Some("État-major"));
        assert_eq!(nom("pastel"), None);
    }
}
