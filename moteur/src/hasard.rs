//! Le hasard du moteur : un Mersenne Twister (MT19937) qui tire exactement les mêmes nombres que le module `random`
//! de Python pour une même graine.
//!
//! Le moteur Python de la 0.3 reste la référence du portage : avec la même graine, les deux moteurs lancent les mêmes
//! dés, et une partie simulée doit donner le même résultat des deux côtés. Les fonctions reprennent celles de Python
//! (`randint`, `random`, `choice`, `shuffle`), avec le même ordre de consommation des nombres.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;

use sha2::{Digest, Sha512};

const N: usize = 624;
const M: usize = 397;
const MATRICE_A: u32 = 0x9908_b0df;
const BIT_HAUT: u32 = 0x8000_0000;
const BITS_BAS: u32 = 0x7fff_ffff;

/// Un générateur de nombres pseudo-aléatoires, compatible avec `random.Random` de Python.
#[derive(Clone)]
pub struct Hasard {
    etat: Box<[u32; N]>,
    position: usize,
}

impl std::fmt::Debug for Hasard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hasard")
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

impl Hasard {
    /// Un générateur semé par un entier, comme `random.Random(graine)` (le signe est ignoré, comme en Python).
    pub fn avec_graine(graine: i128) -> Self {
        let mut valeur = graine.unsigned_abs();
        let mut cle = Vec::new();
        while valeur > 0 {
            // Découpe en mots de 32 bits, le mot de poids faible d'abord : la troncature est voulue.
            cle.push((valeur & 0xffff_ffff) as u32);
            valeur >>= 32;
        }
        if cle.is_empty() {
            cle.push(0);
        }
        Self::par_cle(&cle)
    }

    /// Un générateur semé par un texte, comme `random.Random("…")` en Python (version 2 de la graine : le texte, suivi
    /// de son empreinte SHA-512, lu comme un grand entier).
    pub fn avec_texte(texte: &str) -> Self {
        let mut octets = texte.as_bytes().to_vec();
        octets.extend_from_slice(&Sha512::digest(texte.as_bytes()));
        // Le grand entier, en gros-boutiste, découpé en mots de 32 bits de poids faible d'abord.
        let mut cle: Vec<u32> = Vec::with_capacity(octets.len() / 4 + 1);
        let mut fin = octets.len();
        while fin > 0 {
            let debut = fin.saturating_sub(4);
            let mut mot = 0u32;
            for octet in octets.get(debut..fin).unwrap_or_default() {
                mot = (mot << 8) | u32::from(*octet);
            }
            cle.push(mot);
            fin = debut;
        }
        // Python retire les mots de poids fort nuls (le texte ne commence jamais par un octet nul, sauf vide).
        while cle.len() > 1 && cle.last() == Some(&0) {
            cle.pop();
        }
        Self::par_cle(&cle)
    }

    /// Un générateur semé par le système, différent à chaque partie.
    pub fn du_systeme() -> Self {
        // RandomState est semé par le système d'exploitation à sa création.
        let graine = RandomState::new().hash_one(std::time::SystemTime::now());
        Self::avec_graine(i128::from(graine))
    }

    fn vide() -> Self {
        Self {
            etat: Box::new([0; N]),
            position: N + 1,
        }
    }

    fn init_genrand(&mut self, graine: u32) {
        self.etat[0] = graine;
        for i in 1..N {
            let precedent = self.etat[i - 1];
            // i < 624 : la conversion ne perd rien.
            self.etat[i] = 1_812_433_253u32
                .wrapping_mul(precedent ^ (precedent >> 30))
                .wrapping_add(i as u32);
        }
        self.position = N;
    }

    fn par_cle(cle: &[u32]) -> Self {
        let mut h = Self::vide();
        h.init_genrand(19_650_218);
        let mut i = 1usize;
        let mut j = 0usize;
        let longueur = cle.len().max(1);
        let mut k = N.max(longueur);
        while k > 0 {
            let precedent = h.etat[i - 1];
            let mot = cle.get(j).copied().unwrap_or(0);
            h.etat[i] = (h.etat[i] ^ (precedent ^ (precedent >> 30)).wrapping_mul(1_664_525))
                .wrapping_add(mot)
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                h.etat[0] = h.etat[N - 1];
                i = 1;
            }
            if j >= longueur {
                j = 0;
            }
            k -= 1;
        }
        k = N - 1;
        while k > 0 {
            let precedent = h.etat[i - 1];
            h.etat[i] = (h.etat[i] ^ (precedent ^ (precedent >> 30)).wrapping_mul(1_566_083_941))
                .wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                h.etat[0] = h.etat[N - 1];
                i = 1;
            }
            k -= 1;
        }
        h.etat[0] = 0x8000_0000;
        h
    }

    fn regenerer(&mut self) {
        let melanger = |haut: u32, bas: u32| (haut & BIT_HAUT) | (bas & BITS_BAS);
        let etat = &mut self.etat;
        for k in 0..N {
            let y = melanger(etat[k], etat[(k + 1) % N]);
            let impair = if y & 1 == 1 { MATRICE_A } else { 0 };
            etat[k] = etat[(k + M) % N] ^ (y >> 1) ^ impair;
        }
        self.position = 0;
    }

    /// Un nombre de 32 bits, comme `genrand_uint32` de Python.
    pub fn mot(&mut self) -> u32 {
        if self.position >= N {
            self.regenerer();
        }
        let mut y = self.etat[self.position];
        self.position += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// `k` bits au hasard (0 à 64), comme `getrandbits(k)` de Python.
    pub fn bits(&mut self, k: u32) -> u64 {
        match k {
            0 => 0,
            1..=32 => u64::from(self.mot() >> (32 - k)),
            _ => {
                let bas = u64::from(self.mot());
                let reste = k.min(64) - 32;
                let haut = u64::from(self.mot() >> (32 - reste));
                bas | (haut << 32)
            }
        }
    }

    /// Un entier de 0 à `n` − 1, comme `_randbelow` de Python (0 si `n` vaut 0).
    pub fn en_dessous(&mut self, n: u64) -> u64 {
        if n == 0 {
            return 0;
        }
        let k = 64 - n.leading_zeros();
        loop {
            let r = self.bits(k);
            if r < n {
                return r;
            }
        }
    }

    /// Un entier de `a` à `b` compris, comme `randint(a, b)` de Python (`a` si l'intervalle est vide).
    pub fn entier(&mut self, a: i64, b: i64) -> i64 {
        if b < a {
            return a;
        }
        let largeur = b.abs_diff(a).saturating_add(1);
        // largeur ≤ 2^64 − 1 et le tirage est < largeur : le résultat reste entre a et b.
        a.wrapping_add(self.en_dessous(largeur) as i64)
    }

    /// Un réel dans [0, 1), comme `random()` de Python.
    pub fn reel(&mut self) -> f64 {
        let a = f64::from(self.mot() >> 5);
        let b = f64::from(self.mot() >> 6);
        (a * 67_108_864.0 + b) / 9_007_199_254_740_992.0
    }

    /// Un indice au hasard dans une liste de `longueur` éléments, comme celui que tire `choice` de Python.
    pub fn indice(&mut self, longueur: usize) -> usize {
        // usize tient dans u64 sur Windows x64, et le tirage est < longueur.
        self.en_dessous(longueur as u64) as usize
    }

    /// Un élément au hasard, comme `choice` de Python ; `None` si la liste est vide.
    pub fn choisir<'a, T>(&mut self, liste: &'a [T]) -> Option<&'a T> {
        if liste.is_empty() {
            return None;
        }
        let i = self.indice(liste.len());
        liste.get(i)
    }

    /// Mélange une liste sur place, comme `shuffle` de Python.
    pub fn melanger<T>(&mut self, liste: &mut [T]) {
        for i in (1..liste.len()).rev() {
            let j = self.indice(i + 1);
            liste.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Les valeurs attendues viennent de Python 3.11 : random.Random(graine).randint(...), etc.

    fn tirages(h: &mut Hasard, a: i64, b: i64, combien: usize) -> Vec<i64> {
        (0..combien).map(|_| h.entier(a, b)).collect()
    }

    #[test]
    fn la_graine_0_tire_comme_python() {
        let mut h = Hasard::avec_graine(0);
        assert_eq!(tirages(&mut h, 1, 100, 8), [50, 98, 54, 6, 34, 66, 63, 52]);
        assert_eq!(tirages(&mut h, 1, 6, 5), [3, 4, 3, 5, 2]);
        assert_eq!(h.bits(32), 2_167_613_558);
        assert_eq!(h.reel(), 0.139_273_705_198_152_63);
    }

    #[test]
    fn la_graine_42_tire_comme_python() {
        let mut h = Hasard::avec_graine(42);
        assert_eq!(tirages(&mut h, 1, 100, 8), [82, 15, 4, 95, 36, 32, 29, 18]);
        assert_eq!(tirages(&mut h, 1, 6, 5), [6, 1, 6, 6, 5]);
        assert_eq!(h.bits(32), 373_399_426);
        assert_eq!(h.reel(), 0.590_492_512_449_039_7);
    }

    #[test]
    fn une_grande_graine_tire_comme_python() {
        let mut h = Hasard::avec_graine(123_456_789);
        assert_eq!(tirages(&mut h, 1, 100, 8), [83, 57, 70, 91, 78, 51, 39, 89]);
        let mut h = Hasard::avec_graine((1i128 << 40) + 5);
        assert_eq!(tirages(&mut h, 1, 100, 8), [65, 67, 35, 85, 4, 68, 98, 98]);
        assert_eq!(tirages(&mut h, 1, 6, 5), [1, 2, 1, 2, 2]);
        assert_eq!(h.bits(32), 3_989_132_457);
    }

    #[test]
    fn une_graine_negative_vaut_sa_valeur_absolue() {
        let mut h = Hasard::avec_graine(-42);
        assert_eq!(tirages(&mut h, 1, 100, 3), [82, 15, 4]);
    }

    #[test]
    fn une_graine_texte_tire_comme_python() {
        let mut h = Hasard::avec_texte("Neo|Kaito|3|False");
        assert_eq!(tirages(&mut h, 1, 100, 5), [51, 28, 85, 1, 42]);
    }

    #[test]
    fn melanger_et_choisir_suivent_python() {
        let mut h = Hasard::avec_graine(7);
        let mut liste: Vec<u32> = (0..10).collect();
        h.melanger(&mut liste);
        assert_eq!(liste, [8, 3, 1, 4, 7, 0, 9, 6, 2, 5]);
        let lettres: Vec<char> = "abcdefg".chars().collect();
        assert_eq!(h.choisir(&lettres), Some(&'e'));
        assert_eq!(h.en_dessous(1_000_000_007), 230_530_419);
    }

    #[test]
    fn une_liste_vide_ne_donne_rien() {
        let mut h = Hasard::avec_graine(1);
        let vide: [u8; 0] = [];
        assert_eq!(h.choisir(&vide), None);
        assert_eq!(h.entier(5, 4), 5);
    }
}
