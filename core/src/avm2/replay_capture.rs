//! Saves the bytes the Wormix client hands to `ReplayLauncher.play`, so a
//! replay that the game downloaded over its own connection can be analysed
//! offline.

use crate::avm2::method::Method;
use crate::avm2::{Activation, Class, FunctionArgs};
use ruffle_wstr::WStr;

/// Remembers `ReplayLauncher.play` once its class is loaded, so each call
/// only needs a pointer comparison.
pub fn register_class<'gc>(
    activation: &mut Activation<'_, 'gc>,
    i_class: Class<'gc>,
    c_class: Class<'gc>,
) {
    let name = i_class.name();
    if &*name.local_name() != WStr::from_units(b"ReplayLauncher")
        || name
            .namespace()
            .as_uri_opt()
            .is_none_or(|uri| &*uri != WStr::from_units(b"ru.pragmatix.wormix.game.replay"))
    {
        return;
    }

    let play = c_class.traits().iter().find_map(|t| {
        (&*t.name().local_name() == WStr::from_units(b"play"))
            .then(|| t.as_method())
            .flatten()
    });
    if play.is_some() {
        tracing::info!("replay capture: watching ReplayLauncher.play");
    }
    activation.context.avm2.replay_capture_method = play;
}

pub fn on_call<'gc>(
    activation: &mut Activation<'_, 'gc>,
    method: Method<'gc>,
    args: FunctionArgs<'_, 'gc>,
) {
    if activation.context.avm2.replay_capture_method != Some(method) || args.is_empty() {
        return;
    }

    let Some(bytes) = args
        .get_at(0)
        .as_object()
        .and_then(|o| o.as_bytearray().map(|b| b.bytes().to_vec()))
    else {
        return;
    };

    let file_name = format!(
        "wormix-replay-{}.bin",
        chrono::Utc::now().timestamp_millis()
    );
    activation.context.ui.save_debug_capture(&file_name, &bytes);
}
