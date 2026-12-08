# Compiler unity_media

Tout se pilote avec `cargo xtask` (depuis le dossier `native/`). Chaque binaire est copié dans
`<out>/<os>/<arch>/`, par défaut `../Plugins/` (relatif à `native/`).

```
Plugins/
├── windows/x64/unity_media.dll
├── linux/x64/unity_media.so
├── macos/universal/unity_media.dylib
├── android/arm64/unity_media.so      (+ armv7, x64, x86)
├── ios/arm64/unity_media.a           (+ sim-arm64, sim-x64)
└── visionos/arm64/unity_media.a      (+ sim-arm64)
```

Les fichiers copiés s'appellent toujours `unity_media` + extension (sans préfixe `lib`), quel que soit l'OS.

Dans Unity, sélectionne chaque binaire et règle ses plateformes/CPU dans l'inspecteur
(ex. `windows/x64` → Windows x86_64 + Editor, `android/arm64` → Android ARM64, `ios/arm64` → iOS ARM64).
Laisse décochées les variantes inutilisées (x86, `sim-*`, etc.).

## Commandes

```bash
cargo xtask list                                # cibles + ce qui est compilable depuis cet OS

cargo xtask build windows-x64                   # depuis Windows
cargo xtask build linux-x64                     # depuis Linux, ou Windows/macOS via cargo-zigbuild
cargo xtask build macos-universal               # depuis macOS (arm64 + x64 fusionnés avec lipo)
cargo xtask build android-arm64 android-armv7   # depuis Windows / Linux / macOS
cargo xtask build ios-arm64                     # depuis macOS
cargo xtask build visionos-arm64                # depuis macOS

cargo xtask build host                          # tout ce qui est compilable ici
cargo xtask build linux-x64 --out ../autre/dossier  # autre dossier de sortie
cargo xtask build linux-x64 --debug             # profil debug
```

`xtask` lance `rustup target add` tout seul (désactivable avec `--no-rustup`).

## Prérequis par cible

| Cible | Hôte requis | Prérequis |
|---|---|---|
| windows-x64 / x86 / arm64 | Windows | Visual Studio Build Tools (MSVC) |
| linux-x64 | Linux, ou Windows/macOS | Linux : `gcc`. Windows/macOS : `cargo install cargo-zigbuild` + Zig (`winget install zig.zig`) |
| linux-arm64 | Linux, ou Windows/macOS | Idem linux-x64 (Zig fournit le cross-linker) |
| macos-universal | macOS | Xcode Command Line Tools |
| android-* | Windows / Linux / macOS | `cargo install cargo-ndk`, Android NDK, variable `ANDROID_NDK_HOME` |
| ios-* | macOS | Xcode |
| visionos-* | macOS | Xcode 15+ avec le SDK visionOS ; si `rustup target add` échoue, repli automatique sur nightly + `-Zbuild-std` |

Les cibles Apple ne se cross-compilent pas depuis Windows/Linux (le SDK Apple est requis) :
utilise un Mac ou un runner CI macOS.

## Équivalents `cargo` à la main

```bash
# Windows / Linux / macOS (cdylib)
rustup target add x86_64-pc-windows-msvc
cargo rustc --release --lib --target x86_64-pc-windows-msvc --crate-type cdylib

# Android (ABI : arm64-v8a, armeabi-v7a, x86_64, x86)
cargo ndk --target arm64-v8a --platform 24 build --release --lib

# macOS universel
cargo rustc --release --lib --target aarch64-apple-darwin --crate-type cdylib
cargo rustc --release --lib --target x86_64-apple-darwin  --crate-type cdylib
lipo -create -output libunity_media.dylib \
  target/aarch64-apple-darwin/release/libunity_media.dylib \
  target/x86_64-apple-darwin/release/libunity_media.dylib

# iOS (bibliothèque statique)
cargo rustc --release --lib --target aarch64-apple-ios --crate-type staticlib

# visionOS : stable si la cible est installable, sinon nightly
cargo rustc --release --lib --target aarch64-apple-visionos --crate-type staticlib
rustup run nightly cargo rustc -Zbuild-std=std,panic_abort --release --lib \
  --target aarch64-apple-visionos --crate-type staticlib
```

## Ce que chaque plateforme sait faire

| Plateforme | Statut |
|---|---|
| Windows | Complet : toutes les apps qui exposent une session média, miniature, contrôles |
| Linux | Complet : tout lecteur MPRIS (miniature pour les pochettes `file://`) |
| macOS | Partiel : Apple Music et Spotify uniquement (AppleScript), pas de miniature native (`artUrl` pour Spotify) |
| Android | La lib se charge mais renvoie une erreur explicite : voir ci-dessous |
| iOS / visionOS | Idem : le sandbox interdit de lire les médias des autres apps |

- **macOS** : MediaRemote (le Now Playing système) est refusé aux processus tiers depuis macOS 15.4.
  La première utilisation déclenche une demande d'autorisation « Automatisation ». Pour une app
  compilée, ajoute `NSAppleEventsUsageDescription` à l'Info.plist (et l'entitlement
  `com.apple.security.automation.apple-events` si tu actives le Hardened Runtime).
- **Android** : lire les sessions média passe par `MediaSessionManager`, qui exige un
  `NotificationListenerService` déclaré dans le manifeste et l'accès aux notifications accordé par
  l'utilisateur. Cela se fait en Java/Kotlin, pas en Rust.
- **iOS / visionOS** : le binaire est lié statiquement (`.a`), le wrapper C# utilise `__Internal`.

## Pourquoi pas un `build.rs` ?

Un `build.rs` s'exécute **avant** la compilation de la lib : il copierait le binaire du build
précédent (et rien au tout premier build). `xtask` compile d'abord, puis copie vers `../Plugins`.