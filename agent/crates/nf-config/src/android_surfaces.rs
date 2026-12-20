//! The Android protected-surface list: what the floor refuses or asks about on the phone.
//!
//! The floor reads two facts before a touch: the front app and the focused screen. On the phone
//! they are the package name (`com.phonepe.app`) and the activity class name
//! (`com.android.settings.Settings$FactoryResetActivity`), both from one `app_list_running` call.
//! Package names are the stable key; labels differ per language and vendor.
//!
//! Two classes, as on the computer:
//! - refuse (`apps`, `window_titles`): password managers, authenticators, the lock screen
//!   credential prompt and NightFoll itself. A tap or typing there is refused unless the request
//!   names the app.
//! - ask (`ask`): money apps, Settings, installers, stores, sending and calling. One yes covers
//!   the rest of the request. Navigation keys, home, back and recents never ask.
//!
//! Evidence: the package names are the public Play Store ids as far as known (best effort, banks
//! especially: the wildcard and whole-word entries exist because a bank ships many ids). Activity
//! names were not captured from a real phone; `Settings` screens are mostly one generic
//! `SubSettings` activity, which is why the whole Settings app asks. A name that is wrong fails
//! open for that one app, which the trial dry run shows (it prints the focused component).

use crate::{AskConfig, ProtectedConfig};

fn v(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|s| (*s).to_string()).collect()
}

impl ProtectedConfig {
    /// The list for the phone.
    pub fn android() -> Self {
        Self {
            enabled: true,
            apps: v(&[
                // password managers and credential stores
                "com.bitwarden.*",
                "com.x8bit.bitwarden",
                "com.agilebits.onepassword",
                "com.onepassword.*",
                "com.lastpass.*",
                "com.dashlane",
                "com.enpass.*",
                "io.enpass.*",
                "com.nordpass.*",
                "proton.android.pass",
                "com.keepersecurity.*",
                "org.keepassdroid",
                "com.kunzisoft.*",
                "keepass2android.*",
                "com.samsung.android.samsungpass",
                "com.google.android.apps.authenticator2",
                // authenticators and one-time codes
                "com.azure.authenticator",
                "com.authy.authy",
                "com.beemdevelopment.aegis",
                "org.fedorahosted.freeotp",
                "com.twofasapp",
                "com.yubico.*",
                // the fingerprint and face prompt of the system
                "com.samsung.android.biometrics.app.setting",
                // NightFoll itself
                "com.nightfoll.*",
            ]),
            panes: Vec::new(),
            window_titles: v(&[
                "confirmlockpassword",
                "confirmlockpattern",
                "confirmlockpin",
                "confirmdevicecredentialactivity",
                "credentialactivity",
                "biometricprompt",
                "deviceadminadd",
                "deviceadminsettings",
                "enterprisedeviceadmin",
            ]),
            extra_apps: Vec::new(),
            ask: AskConfig {
                apps: v(&[
                    // UPI and wallets
                    "com.google.android.apps.nbu.paisa.user",
                    "com.google.android.apps.walletnfcrel",
                    "com.phonepe.*",
                    "net.one97.paytm",
                    "in.org.npci.*",
                    "com.dreamplug.*",
                    "com.samsung.android.spay",
                    "com.mobikwik_new",
                    "com.freecharge.android",
                    "in.amazon.mshop.android.shopping.pay",
                    "com.paypal.*",
                    "com.venmo",
                    "com.squareup.cash",
                    "com.revolut.*",
                    "com.transferwise.*",
                    "com.wise.*",
                    // banks (many ids each): a prefix or a whole word
                    "com.sbi.*",
                    "com.snapwork.hdfc",
                    "com.hdfcbank.*",
                    "com.csam.icici.*",
                    "com.icicibank.*",
                    "com.axis.*",
                    "com.upi.axispay",
                    "com.kotak.*",
                    "com.msf.kbank.*",
                    "com.infrasofttech.*",
                    "com.canarabank.*",
                    "com.bankofbaroda.*",
                    "com.idfcfirstbank.*",
                    "com.yesbank.*",
                    "bank",
                    "banking",
                    "netbanking",
                    "mobilebanking",
                    "upi",
                    "wallet",
                    "payments",
                    // brokers, crypto and cards
                    "com.zerodha.*",
                    "com.nextbillion.groww",
                    "in.upstox.*",
                    "com.coinbase.*",
                    "com.binance.*",
                    "com.coindcx.*",
                    "com.wazirx.*",
                    // permission dialogs ("Allow"), stores and subscriptions
                    "com.android.permissioncontroller",
                    "com.google.android.permissioncontroller",
                    "com.android.vending",
                    "com.sec.android.app.samsungapps",
                    // installing and removing apps, the Settings app (factory reset, accounts,
                    // security and network reset live behind one generic activity)
                    "com.google.android.packageinstaller",
                    "com.android.packageinstaller",
                    "com.samsung.android.packageinstaller",
                    "com.android.settings",
                    "com.samsung.android.settings",
                    "com.samsung.android.app.settings.*",
                    "com.sec.android.app.safemode",
                    "com.google.android.apps.work.clouddpc",
                ]),
                screens: v(&[
                    "factoryreset",
                    "masterclear",
                    "eraseall",
                    "resetdevice",
                    "resetnetwork",
                    "removeaccount",
                    "accountsyncsettings",
                    "deviceadmin",
                    "uninstallapp",
                    "uninstalleractivity",
                    "managedeviceadmin",
                    "simlock",
                    "encryption",
                    "unknownsources",
                    "installunknownapps",
                    "accessibilitysettings",
                    "payment",
                    "checkout",
                    "billing",
                ]),
                send_apps: v(&[
                    "com.whatsapp",
                    "com.whatsapp.w4b",
                    "org.telegram.*",
                    "org.thoughtcrime.securesms",
                    "com.google.android.apps.messaging",
                    "com.samsung.android.messaging",
                    "com.android.mms",
                    "com.google.android.gm",
                    "com.microsoft.office.outlook",
                    "com.google.android.apps.dynamite",
                    "com.slack",
                    "com.discord",
                    "com.instagram.android",
                    "com.facebook.orca",
                    "com.facebook.katana",
                    "com.twitter.android",
                    "com.linkedin.android",
                    "com.snapchat.android",
                    "com.microsoft.teams",
                    "us.zoom.videomeetings",
                ]),
                call_apps: v(&[
                    "com.google.android.dialer",
                    "com.samsung.android.dialer",
                    "com.android.dialer",
                    "com.android.incallui",
                    "com.samsung.android.incallui",
                    "com.android.server.telecom",
                    "com.android.phone",
                    "com.google.android.contacts",
                    "com.samsung.android.contacts",
                    "com.android.contacts",
                    "com.google.android.apps.tachyon",
                ]),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_list_is_filled_and_the_computer_list_is_not_asking() {
        let p = ProtectedConfig::android();
        assert!(p.enabled && !p.apps.is_empty() && !p.ask.apps.is_empty());
        assert!(!p.ask.screens.is_empty() && !p.ask.send_apps.is_empty());
        assert!(ProtectedConfig::default().ask == AskConfig::default());
    }

    #[test]
    fn entries_are_lowercase_free_of_spaces_and_unique() {
        let p = ProtectedConfig::android();
        for list in [
            &p.apps,
            &p.window_titles,
            &p.ask.apps,
            &p.ask.screens,
            &p.ask.send_apps,
            &p.ask.call_apps,
        ] {
            let mut seen = std::collections::HashSet::new();
            for e in list {
                assert!(!e.contains(' ') && !e.is_empty(), "{e}");
                assert!(seen.insert(e.to_lowercase()), "duplicate {e}");
            }
        }
        for e in p.window_titles.iter().chain(&p.ask.screens) {
            assert!(e.chars().all(|c| c.is_ascii_lowercase()), "{e}");
        }
    }
}
