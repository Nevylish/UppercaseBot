# UppercaseBot

Bot Discord qui crée et renomme des salons avec des majuscules alternatives. Par exemple, `A SUPER Channel` devient `𝖠-𝖲𝖴𝖯𝖤𝖱-𝖢hannel`.

## Commandes

| Commande | Utilisation |
| --- | --- |
| `/create-channel` | Crée un salon textuel, forum ou d'annonces. Choisissez une catégorie dans les suggestions ou laissez le bot reprendre celle du salon courant. |
| `/rename-channel` | Renomme un salon sélectionné dans les suggestions ou saisi par nom ou identifiant. La recherche reconnaît les majuscules alternatives. |
| `/about` | Affiche un exemple de conversion, les permissions et les liens du bot. |

Seules les lettres ASCII de `A` à `Z` et les espaces ordinaires sont convertis. Le bot a besoin de **Gérer les salons**. Discord propose les deux commandes de modification par défaut aux membres qui disposent également de cette permission. L'administrateur peut modifier l'accès aux commandes dans les intégrations du serveur. À l'exécution, le bot vérifie les permissions serveur **Gérer les salons**, **Gérer le serveur** ou **Administrateur** pour le membre.

## Démarrage local

Installez Rust 1.89 ou plus récent avec Cargo. Sous Windows, la chaîne MSVC requiert les outils C++ de Visual Studio et le Windows SDK.

Copiez `.env.example` vers `.env`, renseignez `TOKEN`, puis lancez le bot depuis la racine du projet.

```shell
cargo run --locked
```

| Variable | Comportement |
| --- | --- |
| `TOKEN` | Jeton du bot Discord. Obligatoire. |
| `ENVIRONMENT` | `DEV` par défaut pour enregistrer les commandes sur un serveur de test. En `RELEASE`, l'enregistrement est global. |
| `DEV_GUILD_ID` | Serveur de test. Par défaut, le port reprend l'identifiant de l'ancien serveur de développement. Renseignez l'identifiant d'un serveur où votre bot est installé. |
| `TOPGG_TOKEN` | Facultatif. En `RELEASE`, publie le nombre de serveurs et de shards sur Top.gg après le démarrage, puis toutes les 30 minutes. |
| `WEBHOOK_URL` | Facultatif. Envoie un embed lors de l'ajout du bot à un serveur. |
| `RUST_LOG` | Niveau de journalisation, `info` par défaut. Les logs sont envoyés à la sortie standard. |

Le bot utilise le nombre de shards recommandé par Discord et l'intent non privilégié `GUILDS`. Les shards s'exécutent dans le même processus avec un cache limité aux salons et aux permissions nécessaires.

## Déploiement avec Docker

Préparez le fichier `.env`, puis démarrez le conteneur.

```shell
docker compose up -d --build
docker compose logs -f uppercase-bot
```

Compose sélectionne le mode `RELEASE`. Les secrets sont fournis au démarrage du conteneur. L'image finale contient le binaire compilé et s'exécute avec un utilisateur non privilégié.

Pour remplacer l'instance Node.js, validez d'abord le mode `DEV` avec un bot de test. Lors du basculement, arrêtez l'instance Node.js avant de lancer le binaire Rust avec le même jeton. En conservant l'application Discord, les installations existantes continuent d'utiliser le même bot.

## Test avec Docker Desktop

Copie `.env.example` vers `.env.dev`, puis renseigne le jeton du bot de test et l'identifiant du serveur où il est installé. La configuration ci-dessous utilise le même Dockerfile que le VPS et enregistre les commandes uniquement sur ce serveur.

```shell
docker compose --env-file .env.dev -p uppercasebot-dev -f docker-compose.yml -f docker-compose.dev.yml up -d --build
docker compose --env-file .env.dev -p uppercasebot-dev -f docker-compose.yml -f docker-compose.dev.yml logs -f uppercase-bot
```

Le conteneur s'appelle `uppercase-bot-dev`. Pour l'arrêter, utilise les mêmes options Compose avec `down`.

Une fois le shard connecté, lance `/about` sur le serveur de test. Avec un compte qui a la permission **Gérer les salons**, crée ensuite un salon `Rust Test` avec `/create-channel`, puis sélectionne-le dans l'autocomplétion de `/rename-channel` pour le renommer en `Docker Test`.


## Vérifications locales

```shell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

Licence GPL-3.0. Voir [LICENSE](LICENSE).
