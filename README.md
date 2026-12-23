# Luciole

De petits widgets posés sur le bureau de Windows 11 : heure et date, météo, agenda, GitHub, Claude, et, seulement quand il y a quelque chose à montrer, musique et notifications.

Le but premier est de consommer le moins possible : environ 5 Mo de mémoire, un processeur presque toujours au repos et un programme de moins de 1 Mo.

## D'où viennent les informations

| Carte | Source |
|---|---|
| Météo | Open-Meteo |
| Agenda | Liens iCal de Google Agenda et d'Outlook |
| GitHub | L'outil `gh`, déjà connecté |
| Claude | `claude -p /usage`, qui n'utilise pas de message |
| Musique | Le lecteur en cours dans Windows, par exemple Spotify |
| Notifications | Le centre de notifications de Windows |

Les liens d'agenda sont privés. Ils restent sur le PC, dans `%LOCALAPPDATA%\Luciole`, jamais dans ce dépôt.

## Paramètres, fermer et rouvrir

L'icône de Luciole est près de l'horloge, avec les icônes masquées (`^`). Un clic dessus ouvre son menu, le même qu'un clic droit sur une carte :

- « Paramètres » : cartes affichées, ville de la météo, liens d'agenda, compte GitHub, applications dont on veut les notifications, lancement avec Windows ;
- « Quitter Luciole ». Pour la rouvrir : menu Démarrer, « Luciole ».

Une carte cachée ne coûte rien : ses informations ne sont plus relevées. La fenêtre des paramètres se dessine seulement quand elle est ouverte ; son contenu est dans `src/panel.rs`, les choix enregistrés dans `src/settings.rs`.

## Compiler et installer

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File outils\installer.ps1
```

L'installation se fait dans `%LOCALAPPDATA%\Programs\Luciole`, avec démarrage automatique et un raccourci dans le menu Démarrer. `installer.ps1 -Desinstaller` retire tout, liens d'agenda compris.

Pour compiler sans Visual Studio, utiliser la version `stable-x86_64-pc-windows-gnullvm` de Rust et ajouter ceci à `~/.cargo/config.toml` :

```toml
[target.x86_64-pc-windows-gnullvm]
linker = "rust-lld"
rustflags = ["-Clinker-flavor=ld.lld", "-Clink-self-contained=yes"]
```

## Tests

`cargo test` lance les tests courants. Ceux marqués `ignore` utilisent le réseau ou le vrai bureau et se lancent un par un. Attention à `lien` : il remplace les liens d'agenda enregistrés.

## Outils

- `outils/mesure.py` : mesure la mémoire et le processeur utilisés.
- `outils/ressources.py` : refait l'icône et la fiche d'identité du programme.
- `outils/toast.ps1` : envoie des notifications d'essai silencieuses.

La police Geist est fournie sous licence OFL (`assets/geist-OFL.txt`).
