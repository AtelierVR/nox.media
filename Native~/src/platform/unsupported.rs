use super::MediaBackend;

pub fn new_backend() -> Result<Box<dyn MediaBackend>, String> {
    let reason = if cfg!(target_os = "android") {
        "Android : la lecture des sessions média exige un NotificationListenerService côté Java, absent de la lib native"
    } else if cfg!(any(target_os = "ios", target_os = "visionos")) {
        "iOS/visionOS : le sandbox interdit de lire les médias des autres applications"
    } else {
        "plateforme non supportée"
    };
    Err(reason.to_string())
}
