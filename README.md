# UppercaseBot

UppercaseBot crée et renomme des salons Discord avec des majuscules alternatives. Par exemple, `A SUPER Channel` devient `𝖠-𝖲𝖴𝖯𝖤𝖱-𝖢hannel`.

- `/create-channel` crée un salon textuel, un forum ou un salon d'annonces. Tu peux choisir une catégorie dans l'autocomplétion.
- `/rename-channel` retrouve un salon par nom, identifiant ou autocomplétion. La recherche reconnaît les majuscules alternatives.
- `/about` affiche un exemple de conversion et les liens utiles.

Ajoute le bot avec les scopes `bot` et `applications.commands`, et donne-lui la permission **Gérer les salons**. Discord propose par défaut les commandes de modification aux membres qui disposent de cette permission.

## Configuration

| Variable | Utilisation |
| --- | --- |
| `TOKEN` | Jeton Discord du bot. Obligatoire. |
| `ENVIRONMENT` | `DEV` enregistre les commandes sur un serveur de test. `RELEASE` les enregistre globalement. Chaque configuration Compose sélectionne son mode. |
| `DEV_GUILD_ID` | Identifiant du serveur de test en mode `DEV`. |
| `TOPGG_TOKEN` | Facultatif. Publie le nombre de serveurs et de shards sur Top.gg en mode `RELEASE`. |
| `WEBHOOK_URL` | Facultatif. Envoie une notification à l'ajout du bot sur un serveur. |
| `RUST_LOG` | Niveau de journalisation. Par défaut, `info`. |
| `UPPERCASEBOT_IMAGE_TAG` | Tag de l'image de production dans Docker Compose. Par défaut, `latest`. |

## Développement local

Installe Rust 1.89 ou plus récent. Depuis la racine du projet, copie `.env.example` vers `.env` et renseigne le jeton du bot de test et `DEV_GUILD_ID`.

```sh
cargo test --locked
cargo run --locked
```

Pour développer avec Docker, utilise Docker Compose 2.24.4 ou plus récent. Copie `.env.example` vers `.env.dev`, renseigne les valeurs de test, puis lance ces commandes.

```sh
docker compose --env-file .env.dev -p uppercasebot-dev -f docker-compose.yml -f docker-compose.dev.yml up -d --build
docker compose --env-file .env.dev -p uppercasebot-dev -f docker-compose.yml -f docker-compose.dev.yml logs -f uppercase-bot
```

Le service compile et teste l'image locale `uppercasebot:dev` et lance le conteneur `uppercase-bot-dev`. Pour l'arrêter, reprends les mêmes options Compose avec `stop`. Pour exécuter uniquement les tests dans Docker, lance `docker build --platform linux/amd64 --target tested .`.

## Publication sur GHCR

Le workflow **Publish Docker image** s'exécute à chaque push sur `master` et peut être relancé manuellement depuis l'onglet **Actions** en sélectionnant cette branche. Docker Buildx compile et teste la version optimisée pour `linux/amd64` avant de la publier sur `ghcr.io/nevylish/uppercasebot`. Les couches Docker et les dépendances Rust compilées sont mises en cache dans GitHub Actions.

Chaque image publiée porte le SHA complet du commit. Le workflow associe aussi `latest` au digest de l'image du commit courant de `master`. Si la branche a avancé pendant une exécution, l'image de cette exécution reste disponible via son SHA. La publication utilise le `GITHUB_TOKEN` fourni par GitHub Actions.

### Rendre le package public

Après la première publication, ouvre le package **uppercasebot** dans l'onglet **Packages** du compte GitHub. Dans **Package settings → Danger Zone → Change visibility**, sélectionne **Public** et confirme. GitHub rend ce changement définitif. Le VPS pourra ensuite télécharger l'image sans se connecter à GHCR. [Documentation GitHub sur la visibilité des packages](https://docs.github.com/en/packages/learn-github-packages/configuring-a-packages-access-control-and-visibility#configuring-visibility-of-packages-for-your-personal-account)

Si le package existait déjà et que GitHub refuse la publication, vérifie dans **Package settings → Manage Actions access** que le dépôt `Nevylish/UppercaseBot` a l'accès **Write**.

## Installation sur le VPS

Sur un VPS `linux/amd64` avec Docker et Docker Compose, place le `docker-compose.yml` de `master` dans ton répertoire de déploiement. Pour une installation existante, remplace le fichier Compose dans le répertoire déjà utilisé et conserve ton `.env`. Pour une première installation, prends `.env.example` comme modèle de `.env` et renseigne les variables de production.

```sh
chmod 600 .env
docker compose pull uppercase-bot
docker compose up -d --no-build uppercase-bot
docker compose logs --tail 50 uppercase-bot
```

Le VPS télécharge l'image précompilée. Le conteneur `uppercase-bot` s'exécute avec un utilisateur non-root et redémarre selon la politique `unless-stopped`. Les identifiants Discord, Top.gg et webhook sont injectés au démarrage à partir de `.env`.

### Mise à jour

Après une publication réussie, utilise `latest` en retirant `UPPERCASEBOT_IMAGE_TAG` de `.env` ou en le réglant sur `latest`. Relance ensuite `docker compose pull uppercase-bot`, puis `docker compose up -d --no-build uppercase-bot`.

### Retour à une version précédente

Retrouve le SHA complet d'une image précédente dans les versions du package GHCR. Inscris le SHA dans `UPPERCASEBOT_IMAGE_TAG` dans `.env`, puis exécute les deux commandes de mise à jour. Cette valeur reste active aux prochains redémarrages. Pour suivre à nouveau la version courante, sélectionne `latest`.

## Licence

[GPL-3.0](LICENSE)
