//! Poser un choix au joueur dans une liste fermée : la troisième fonction du moteur, à côté de `entree` et
//! `sortie`.
//!
//! `choisir(titre, options)` renvoie l'indice de l'option choisie. Une option grisée dit pourquoi elle ne se choisit
//! pas. La console numérote les options ; la page en fait des boutons. Sans `choisir`, le moteur garde son
//! comportement d'avant : c'est le MJ qui mène le combat (REGLES.md 7.8).

/// Une option d'un choix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionChoix {
    pub libelle: String,
    /// Non vide : l'option est grisée, et c'est la raison pour laquelle on ne peut pas la choisir.
    pub raison: String,
}

impl OptionChoix {
    pub fn possible(libelle: impl Into<String>) -> Self {
        Self {
            libelle: libelle.into(),
            raison: String::new(),
        }
    }

    pub fn grisee(libelle: impl Into<String>, raison: impl Into<String>) -> Self {
        Self {
            libelle: libelle.into(),
            raison: raison.into(),
        }
    }

    pub fn active(&self) -> bool {
        self.raison.is_empty()
    }
}

/// La fonction qui pose un choix au joueur et rend l'indice de l'option choisie.
pub type Choisir<'a> = dyn FnMut(&str, &[OptionChoix]) -> usize + 'a;

/// Le choix en console : une liste numérotée, et on tape le numéro. Un numéro grisé redit sa raison.
pub fn choisir_console<'a>(
    mut entree: impl FnMut(&str) -> String + 'a,
    mut dire: impl FnMut(&str) + 'a,
) -> impl FnMut(&str, &[OptionChoix]) -> usize + 'a {
    move |titre: &str, options: &[OptionChoix]| {
        dire(titre);
        for (numero, option) in options.iter().enumerate() {
            let grisee = if option.active() {
                String::new()
            } else {
                format!("  (impossible : {})", option.raison)
            };
            dire(&format!("  {}. {}{grisee}", numero + 1, option.libelle));
        }
        loop {
            let reponse = entree("> ");
            let reponse = reponse.trim();
            let numero = reponse
                .parse::<usize>()
                .ok()
                .filter(|n| reponse.bytes().all(|c| c.is_ascii_digit()) && (1..=options.len()).contains(n));
            let Some(numero) = numero else {
                dire(&format!("Tape un nombre entre 1 et {}.", options.len()));
                continue;
            };
            match options.get(numero - 1) {
                Some(option) if option.active() => return numero - 1,
                Some(option) => dire(&format!("Impossible : {}.", option.raison)),
                None => dire(&format!("Tape un nombre entre 1 et {}.", options.len())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn la_console_numerote_et_refuse_une_option_grisee() {
        let reponses = RefCell::new(vec!["2", "x", "1"]);
        let dits = RefCell::new(Vec::<String>::new());
        let mut choisir = choisir_console(
            |_| reponses.borrow_mut().remove(0).to_string(),
            |t| dits.borrow_mut().push(t.to_string()),
        );
        let options = [
            OptionChoix::possible("Attaquer"),
            OptionChoix::grisee("Recharger", "chargeur plein"),
        ];
        assert_eq!(choisir("Ton tour", &options), 0);
        drop(choisir);
        let dits = dits.into_inner();
        assert_eq!(dits[1], "  1. Attaquer");
        assert_eq!(dits[2], "  2. Recharger  (impossible : chargeur plein)");
        assert!(dits.contains(&"Impossible : chargeur plein.".to_string()));
        assert!(dits.contains(&"Tape un nombre entre 1 et 2.".to_string()));
    }
}
