# Luciole

De petits widgets posés sur le bureau de Windows : musique, heure, météo, agenda, notifications, GitHub et usage de tes IA.

![Les cartes de Luciole sur le bureau, et sa fenêtre de bienvenue](assets/apercu.webp)

## Installer

1. Télécharge [**Luciole.exe**](https://github.com/h-campos/luciole/releases/latest/download/Luciole.exe).
2. Lance-le. Il s'installe tout seul, sans droits d'administrateur, et ouvre une courte présentation.
3. Choisis tes modules et règle-les. Tout reste modifiable ensuite.

Windows peut afficher « Windows a protégé votre ordinateur », car le programme n'est pas signé. Clique sur « Informations complémentaires », puis sur « Exécuter quand même ».

Il faut Windows 11 ou Windows 10 en 64 bits. Luciole est testé sur Windows 11.

## Les modules

| Module | Ce qu'il montre | Ce qu'il lui faut |
|---|---|---|
| Musique | Pochette, lecture et volume, seulement quand un morceau est lancé | Spotify ou un autre lecteur |
| Heure | L'heure et la date, et le mois en grande largeur | Rien |
| Météo | Le temps qu'il fait et la pluie à venir, et les prochaines heures en grande largeur | Ta ville |
| Agenda | Tes prochains rendez-vous | Ton agenda Google ou Outlook, relié depuis les paramètres |
| Notifications | Les notifications des applications et des sites que tu choisis, seulement quand il y en a | L'accord de Windows |
| GitHub | Tes contributions des onze dernières semaines, ou des vingt-six en grande largeur | L'outil [`gh`](https://cli.github.com), connecté à ton compte |
| IA | Ce qu'il reste de tes abonnements, et ce que coûtent tes API | Au moins une IA reliée, voir plus bas |

Un module désactivé ne coûte rien : ses informations ne sont plus relevées.

## Au quotidien

L'icône de Luciole est près de l'horloge, parfois rangée derrière la flèche `^`. Un clic dessus ouvre son menu, le même qu'un clic droit sur une carte : les paramètres, et « Quitter Luciole ». Pour la rouvrir, cherche « Luciole » dans le menu Démarrer.

**Mises à jour.** Luciole regarde toutes les deux heures si une nouvelle version est sortie et te prévient. Elle ne télécharge et n'installe rien sans ton clic. Le numéro de version est dans les paramètres, en bas du menu, et la mise à jour se lance depuis la page « Général ».

**Disposition.** Dans les paramètres, la page « Disposition » montre ton écran en réduction : fais glisser les cartes où tu veux, et choisis le coin de l'écran. Pour qu'une carte prenne une ou deux colonnes, passe la souris dessus, ou ouvre la page de son module. Au clavier, `Tab` choisit une carte et les flèches la déplacent.

**Relier un agenda.** Dans les paramètres de Luciole, page « Agenda », clique sur « Relier » : un guide montre les étapes, et le lien est pris dès que tu le copies. La carte apparaît sur le bureau une fois l'agenda relié.

- Google : [paramètres de Google Agenda](https://calendar.google.com/calendar/r/settings), ton agenda sous « Paramètres de mes agendas », « Intégrer l'agenda », puis « Adresse secrète au format iCal ».
- Outlook : [pro](https://outlook.office.com/calendar/) ou [perso](https://outlook.live.com/calendar/), la roue dentée, « Calendriers partagés », « Publier un calendrier » avec tous les détails, puis le lien ICS.

Ce lien donne accès à ton agenda : ne le partage pas. Avec un compte professionnel ou scolaire, l'administrateur peut l'avoir bloqué.

**Relier une IA.** Dans les paramètres de Luciole, page « IA », clique sur celles que tu utilises : un guide montre les étapes. La carte montre la limite la plus entamée de chacune. Arrête la souris dessus pour voir le détail, et clique sur une IA pour ouvrir sa page d'usage.

| IA | Ce qui s'affiche | Ce qu'il lui faut |
|---|---|---|
| Claude | Session et semaine | [Claude Code](https://claude.com/claude-code), connecté à ton compte |
| ChatGPT | Les limites de Codex | [Codex](https://developers.openai.com/codex/cli), connecté à ton compte |
| Copilot | Quota du mois | L'outil [`gh`](https://cli.github.com), connecté à ton compte |
| Gemini | Les limites d'Antigravity | [Antigravity CLI](https://antigravity.google/docs/cli/install), connecté à ton compte |
| API OpenAI | Dépense du mois | Une [clé admin](https://platform.openai.com/settings/organization/admin-keys) de l'organisation |
| API Anthropic | Dépense du mois | Une [clé admin](https://platform.claude.com/keys/admin-keys) de l'organisation |
| OpenRouter | Part du plafond de la clé, ou solde du compte | Une [clé](https://openrouter.ai/keys) |
| DeepSeek | Solde du compte | Une [clé](https://platform.deepseek.com/api_keys) |

Pour OpenAI et Anthropic, une clé ordinaire ne donne pas les dépenses. Une clé admin permet aussi de gérer l'organisation : Luciole ne s'en sert que pour lire la dépense. Le quota de Copilot vient d'une adresse que GitHub ne documente pas, et qui peut donc changer.

**Désinstaller.** Paramètres de Windows, « Applications installées », « Luciole ». Tout est retiré, réglages, liens d'agenda et clés compris.

## Tes informations

Il n'y a ni compte, ni publicité, ni mesure d'audience. Tes réglages, tes liens d'agenda et tes clés restent sur ton PC, dans `%LOCALAPPDATA%\Luciole`. Les clés y sont chiffrées par Windows : seule ta session peut les relire. Luciole contacte seulement :

- [Open-Meteo](https://open-meteo.com) pour la météo et la recherche de ville ;
- Google ou Outlook, avec le lien d'agenda que tu as donné ;
- GitHub, pour tes contributions et pour les mises à jour ;
- les IA que tu as reliées, pour ton usage : à travers leur outil officiel pour un abonnement, ou directement avec ta clé pour une API.

Le presse-papiers n'est lu que pour y trouver un lien d'agenda ou une clé : pendant que son guide est ouvert, et jusqu'à ce que le lien ou la clé arrive. Le contenu des notifications n'est jamais enregistré ; Luciole retient seulement le nom des applications et des sites.

## Pour les développeurs

Luciole est écrit en Rust et dessine ses cartes lui-même, sans navigateur embarqué. Le but premier est de consommer le moins possible : quelques Mo de mémoire, un processeur presque toujours au repos et un programme de moins de 1 Mo.

```powershell
cargo build --release
target\release\luciole.exe --ici
```

`--ici` lance le programme sans l'installer. Sans cette option, il s'installe dans `%LOCALAPPDATA%\Programs\Luciole`. `--silencieux` installe sans ouvrir de fenêtre, et `--desinstaller` retire tout.

Pour compiler sans Visual Studio, prends la version `stable-x86_64-pc-windows-gnullvm` de Rust. Les réglages nécessaires sont déjà dans `.cargo/config.toml`.

**Tests.** `cargo test` lance les tests courants. Ceux marqués `ignore` utilisent le réseau ou le vrai bureau et se lancent un par un. Attention à `lien` : il remplace les liens d'agenda enregistrés.

**Outils.** `outils/mesure.py` mesure la mémoire et le processeur utilisés, `outils/icone.py` refait l'icône, `outils/apercu.py` refait l'image de cette notice, `outils/ailleurs.py` lance un essai dans une session Windows invisible, `outils/toast.ps1` envoie des notifications d'essai.

**Publier une version.** Change le numéro dans `Cargo.toml`, ajoute la section correspondante dans `NOUVEAUTES.md`, puis envoie sur `main`. GitHub teste, compile et publie `Luciole.exe`. Les Luciole déjà installées le proposent dans les deux heures.

## Licence

Le code est sous [licence MIT](LICENSE). La police Geist est fournie sous licence OFL (`assets/geist-OFL.txt`). Les logos et les noms des autres applications appartiennent à leurs propriétaires.
