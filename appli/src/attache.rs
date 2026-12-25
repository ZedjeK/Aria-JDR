//! Le serveur du MJ meurt avec le jeu. Un programme lancé par un autre lui survit : la fenêtre fermée en pleine partie,
//! un plantage ou un arrêt par le Gestionnaire des tâches laisseraient `llama-server` tourner seul, avec la mémoire de
//! la carte graphique et le port 8080. Windows sait lier leurs vies : un « job » dont le jeu tient la seule poignée, et
//! qui arrête ses processus quand elle se ferme, donc quand le jeu finit, quelle qu'en soit la façon.
//!
//! Seul le serveur y entre : la nouvelle version lancée par une mise à jour, la copie qui finit une désinstallation et
//! l'Explorateur doivent, eux, survivre au jeu. À retirer quand le socle offrira la même chose
//! (ZedjeK/Aria-Modele#522).

use std::process::Child;

/// Un job de Windows qui arrête ses processus quand il est lâché.
#[cfg(windows)]
struct Job(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl Job {
    #[allow(unsafe_code, reason = "l'API des jobs de Windows")]
    fn nouveau() -> windows::core::Result<Self> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };

        // SAFETY : aucun pointeur n'est donné ; la poignée rendue est neuve, et à nous seuls.
        let brute = unsafe { CreateJobObjectW(None, windows::core::PCWSTR::null()) }?;
        // SAFETY : la poignée vient d'être créée, elle est valide et n'a pas d'autre propriétaire.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(brute.0) });
        let mut limites = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limites.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let taille = u32::try_from(std::mem::size_of_val(&limites)).unwrap_or(0);
        // SAFETY : `limites` vit pendant tout l'appel, et `taille` est la sienne ; la poignée est celle du job.
        unsafe {
            SetInformationJobObject(
                HANDLE(job.0.as_raw_handle()),
                JobObjectExtendedLimitInformation,
                (&raw const limites).cast(),
                taille,
            )
        }?;
        Ok(job)
    }

    #[allow(unsafe_code, reason = "l'API des jobs de Windows")]
    fn attacher(&self, processus: &Child) -> windows::core::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::AssignProcessToJobObject;

        // SAFETY : les deux poignées sont tenues par `self` et `processus`, qui vivent pendant tout l'appel.
        unsafe { AssignProcessToJobObject(HANDLE(self.0.as_raw_handle()), HANDLE(processus.as_raw_handle())) }
    }
}

/// Attache ce serveur à la vie du jeu.
///
/// # Errors
///
/// Windows refuse le job : le serveur tourne quand même, et s'arrête avec la partie comme d'habitude.
#[cfg(windows)]
pub fn au_jeu(processus: &Child) -> Result<(), String> {
    // Jamais lâché : c'est la fin du processus du jeu qui ferme la poignée.
    static JOB: std::sync::OnceLock<Result<Job, String>> = std::sync::OnceLock::new();
    JOB.get_or_init(|| Job::nouveau().map_err(|e| e.message()))
        .as_ref()
        .map_err(Clone::clone)?
        .attacher(processus)
        .map_err(|e| e.message())
}

/// Hors de Windows, rien à attacher : le jeu n'y tourne que pour ses tests.
///
/// # Errors
///
/// Jamais.
#[cfg(not(windows))]
pub fn au_jeu(_: &Child) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    /// Un programme de Windows qui dure bien plus que le test.
    fn long() -> Child {
        let systeme = std::env::var("SystemRoot").unwrap();
        Command::new(format!(r"{systeme}\System32\ping.exe"))
            .args(["-n", "120", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    fn fini_en(processus: &mut Child, delai: Duration) -> bool {
        let limite = Instant::now() + delai;
        while Instant::now() < limite {
            if processus.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn le_serveur_attache_s_arrete_avec_le_job_et_lui_seul() {
        let (mut serveur, mut autre) = (long(), long());
        let job = Job::nouveau().unwrap();
        job.attacher(&serveur).unwrap();
        assert!(!fini_en(&mut serveur, Duration::from_millis(200)));
        drop(job);
        let arrete = fini_en(&mut serveur, Duration::from_secs(5));
        let survit = autre.try_wait().unwrap().is_none();
        let _ = serveur.kill();
        autre.kill().unwrap();
        autre.wait().unwrap();
        assert!(arrete, "le serveur attaché tourne encore");
        assert!(survit, "un programme pas attaché ne doit pas être arrêté");
    }
}
