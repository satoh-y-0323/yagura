# tauri-plugin-notification (vendored)

A copy of the Tauri notification plugin with two changes. On Linux and the BSDs, the
`ActivationToken` a notification server sends with a click rides on the `actionPerformed`
event (`ActionPerformed::activation_token`), so the GUI can hand it to GTK and be let to the
front. And there it talks to the session bus through `zbus` 6 instead of 5, which had no fix for
GHSA-pw6x-mf6v-82h4 when the copy was changed. No upstream version carries either. Windows and macOS behave as upstream.

- Upstream version: `2.8.1`
- Crate: `https://static.crates.io/crates/tauri-plugin-notification/tauri-plugin-notification-2.8.1.crate`
- Crate SHA-256: `14a226bfb8189ec4ab2c1936e66330ad06c44d9f6c54a674338208491dee177f`
- Seen upstream version: `2.8.1`
- Patch: `vendor/tauri-plugin-notification.patch` (unified diff from the crate to the copy,
  paths relative to the crate root)

The patch is the whole intended difference:

- `src/desktop.rs` and `src/models.rs`: the activation token, and the tests of it
- `src/desktop.rs` and `Cargo.toml`: `zbus` 6, which dropped the blocking API upstream uses, so a
  thread of the plugin's own keeps the connection running
- `Cargo.lock`: removed, so the copy resolves against the workspace lock
- `Cargo.toml`: `doctest = false`. The crate ships without the upstream `test/` directory, and
  its doc examples only build in the upstream repository's layout; the copy's unit tests
  cover its behavior

`python scripts/dep-audit/dep_audit.py --only vendor` confirms that the crate at the URL has the
SHA-256 above, that the crate with the patch applied is the copy, and that the copy is the table
below, file for file. It also reads the advisories for the copy, fails once crates.io has a
stable version newer than the seen one, and fails when `Cargo.lock` takes the plugin from a
registry instead of this copy.

## Reapplying the patch

1. Download the `.crate` of the version to move to from the URL above (with that version).
2. Check its SHA-256 against the `checksum` crates.io publishes for it.
3. Unpack it and apply the patch in the unpacked directory: `git apply <repository>/vendor/tauri-plugin-notification.patch`.
   Resolve what does not apply, then regenerate the patch from the unpacked crate to the
   result.
4. Replace `vendor/tauri-plugin-notification/` with the result and regenerate the table below.
5. Update the upstream version, the crate URL and SHA-256, and the seen upstream version.
6. Run the copy's tests on Linux: `cargo test -p tauri-plugin-notification`.

A newer stable upstream fails the vendor check until it is decided whether to reapply the patch
on it or keep the copy as it is. Changing the seen upstream version to that version is the
record of that decision.

When a later stable clippy flags upstream code in the copy, fix it in the patch and offer the
fix upstream as well.

## Dropping the copy

Once an upstream version carries the activation token and a `zbus` past the advisory, remove the `[patch.crates-io]` entry and
the workspace member from `Cargo.toml`, this record, the patch, the copy, and the check of the
copy in `scripts/dep-audit/dep_audit.py`.

## Files

| File | SHA-256 |
|---|---|
| `.cargo_vcs_info.json` | `4d3586429db90122a20ac6d43012d011ceac6f2e95caaa76dad932d1e0ba3868` |
| `android/.gitignore` | `fdbd5cf7c75f19d686ef755ac21d20dd525ff9495eaca3acb40e81fd3d99c173` |
| `android/build.gradle.kts` | `5ede85b3e95a05f2a87ae8a65abfbd33ce11972311a72ed5e9a9cbe52948184c` |
| `android/consumer-rules.pro` | `56fd960cf225f6ca40f982b13a5dbb0d8bc3dfde13ff76422825c6070d0a1890` |
| `android/settings.gradle` | `cdbf9332339f23671a3a52024f7485aaad2c9689e2561b07f4eee5d0718069ef` |
| `android/src/androidTest/java/ExampleInstrumentedTest.kt` | `3bd3058e98fbe0f1bb296619a294c13f28549c718b366e7880d5459dea9fe434` |
| `android/src/main/AndroidManifest.xml` | `39dd2fb0db9681ecd0a858d33294c892983acd4bc4569024320b56ced752f0e5` |
| `android/src/main/java/AssetUtils.kt` | `095f39c684fa42554e8550609bfca3e3ae1d397ff5553eed6eff19009b0bd9be` |
| `android/src/main/java/ChannelManager.kt` | `d6c239d649f31933b00cdd5d0595b55016524e71f63e4c90660be74fa1f2f761` |
| `android/src/main/java/Notification.kt` | `46a8c2323c3cdbe15f5c5888fd483dcc25561d3017a7822a958636a8907cb44d` |
| `android/src/main/java/NotificationAttachment.kt` | `00a136e989266bf84dae24513c48e37abd43de193538a1aacef8a7620953b484` |
| `android/src/main/java/NotificationPlugin.kt` | `a8389675ccbcb136580cfbbc3b5d640660e29106ce3fbf8235566fd61d717848` |
| `android/src/main/java/NotificationSchedule.kt` | `3d29de030405df1d9e24ccee46837895d933e4e1a6c78851a28f2a7d9db5300e` |
| `android/src/main/java/NotificationStorage.kt` | `05493552b273c4f0de5e27861a4c520abd63c0f1935ac1c61d50aac0fe9843d6` |
| `android/src/main/java/TauriNotificationManager.kt` | `e6f6ec5053cea2e93cc559405324e01b377d6defa40561128acb57713d203fd0` |
| `android/src/main/res/drawable/ic_transparent.xml` | `cc0169aee645a3ea84331350078ef319e1b1e0da858bf710ea78cccb73b4a41d` |
| `android/src/test/java/ExampleUnitTest.kt` | `4ba3746d4f1397f94f0964f9985bc0f8f038ea3281877437b8cf974601048afc` |
| `api-iife.js` | `e49db3a890dd327934fb91c4c38d7d2c23f8ab6f489d9e32ee10311136de7652` |
| `build.rs` | `25936ea8beaebb25616b6caad3002955a45d0a65b51ba71092fd94b738c9b7dc` |
| `Cargo.toml` | `3ec440356f25bfa0c019e2145592af84767f4595cfcdae82cce0a3f8e5f8cff6` |
| `Cargo.toml.orig` | `47982d1c6dec65122fda9e0f1cd949450c065f0008063782d7e29c5a3489288c` |
| `CHANGELOG.md` | `b25641c2f68497999b3b869fc440b359953f3caac0f3d89a251ab1b6bbed0807` |
| `ios/.gitignore` | `bc9466a4cd82cf38d2a4471c15c5c6b8153182f361a72c9926a9f422d966e3b0` |
| `ios/Package.swift` | `abbac0555772789fcc618005511e35abca800670eb43906635315fa1174410b8` |
| `ios/README.md` | `21306ceb647682737400a2dd93cfadb634706010db16ddbbc666b47295f9943d` |
| `ios/Sources/Notification.swift` | `923266e0698767d2531d593fe888da01648785e545f4edea45ce8f09e7c38d45` |
| `ios/Sources/NotificationCategory.swift` | `1e3f959c14ca25e3687efd727a52d02a777705a440fbe0ae233bece421629d97` |
| `ios/Sources/NotificationHandler.swift` | `b9541ff03456c1d3a852bf410b9566a8408c0e22f6be5f881e223cdc0e4432b0` |
| `ios/Sources/NotificationManager.swift` | `86c54af979ba5981d2db6418a4714b091c88c39f63133f4f3013e9482d33de03` |
| `ios/Sources/NotificationPlugin.swift` | `26d437be6c99fed91958fadb52bb88941dc5711267c0795ccbf3680474b9a103` |
| `ios/Tests/PluginTests/PluginTests.swift` | `c7994598153916622bb4f87bbe4c137aee3d5facb7252ffd52eec67174103064` |
| `LICENSE.spdx` | `eb8a6c84630461b352badcab1dbe5d0168c56d377358b2b8c86b51003272d5ef` |
| `LICENSE_APACHE-2.0` | `0cec06e0e55fbc3dc5cee4fca9b607f66cb8f4e4dbcf3b3c013594dd156732e9` |
| `LICENSE_MIT` | `89ff9689dcf9dd53968785d05a26f7898bb169dbfcada8d032b3e68cf0d55607` |
| `permissions/autogenerated/commands/batch.toml` | `d504c9c4d9bd6306db20f7b1627e7da106f1148919c388537a99587f9a3c39a9` |
| `permissions/autogenerated/commands/cancel.toml` | `29998cc49205d6a64aa60c3c78994304467e57faf2b0167cd7d7ccf0c125d703` |
| `permissions/autogenerated/commands/check_permissions.toml` | `3c617ea5a3f35a07f0e684992293ed8ae23df4f4cbaae6a48ec8713dc77cfaba` |
| `permissions/autogenerated/commands/create_channel.toml` | `a841e7d72a4d84f497f04cb2f22b47cbeb28836aae4710bc98e87bfda920b908` |
| `permissions/autogenerated/commands/delete_channel.toml` | `2f59bebc25b2001a057272c4fda4549c963c655554b3102c27e899cc203dea1b` |
| `permissions/autogenerated/commands/get_active.toml` | `4df6ee3a743d0c218f1437e0700afafc0f09b0db10493866489bea15b291da3c` |
| `permissions/autogenerated/commands/get_pending.toml` | `93e23be21ab42372fe13eebc5bdcef10043b3f101fde9dfda2ae5d05fc0e297f` |
| `permissions/autogenerated/commands/is_permission_granted.toml` | `2fed0eb6316b060f51fe84c7973a1482442b8df4fe619dbe0d8e0689f6fd2f0a` |
| `permissions/autogenerated/commands/list_channels.toml` | `cf64b6b1ab3cf4fa79c324ad00b1677348bb6390c023972941706c2332508290` |
| `permissions/autogenerated/commands/notify.toml` | `6be9cdcd2d4c6e45ad6bf2db65b2342ecd442c1bb7b35c42a809b73652985322` |
| `permissions/autogenerated/commands/permission_state.toml` | `0db9a97b661bafa8f70594808eb03779e8443190a8250b576940b4140ffc1fc3` |
| `permissions/autogenerated/commands/register_action_types.toml` | `37f457370a77e05b8239f9a538ca1a7782df20aa959a7176ee10ad6cc5706674` |
| `permissions/autogenerated/commands/register_listener.toml` | `053a018f95c410ef07d73f4dd64ca0320b8b08d06aeb4f3c0a572b3ce1c7896b` |
| `permissions/autogenerated/commands/remove_active.toml` | `241824aee998b2c4c9fbac780546a877c8ea525c68ac8085eb9dfad70d9fa1a9` |
| `permissions/autogenerated/commands/remove_listener.toml` | `224c63d27a1e13e6a84b76f9ea7e57c84f6a24380c60f295805ca545cb8043c1` |
| `permissions/autogenerated/commands/request_permission.toml` | `dc431482503c7709da73a930d9c21efd09dec721ce87eda0fb20ceb733f039ac` |
| `permissions/autogenerated/commands/show.toml` | `ca3940ce9bf2b4329b8a88ea95728b3e3a429ac17050d0671a783c530e522647` |
| `permissions/autogenerated/reference.md` | `1e2f9ed3c5faf052c10389a902e5b1b49151b629e4f644d707952603d29f60df` |
| `permissions/default.toml` | `294cef1a8de85c503e376665c9bb49eecc2ac46180f095415e6484b6bd71fd5c` |
| `permissions/schemas/schema.json` | `f88ed2ab5ec020c409840542537e37c642ec6ca1bb66140eb9726aeb4534df82` |
| `README.md` | `bfca50dbf3054907e72ee085ce691b6c92236f3d9fbbca8db17869b981a2a061` |
| `SECURITY.md` | `400507bc36e47e71f99199e78b4f9eb11aedc32f2bd8a0269247d693359a7078` |
| `src/commands.rs` | `0713539d6cf111c915b74ac0e826c52d43f2957d66c6d6fdfbbdf300df45da78` |
| `src/desktop.rs` | `af7dac7c29c084639599d76bb8a5b472c2f459419e4e69fb247c134fce08d186` |
| `src/error.rs` | `3584dcb36d8f73dafc78137d09135c04b04875f923e6de222a62c8a29f4fe367` |
| `src/init-iife.js` | `9867ce33aac437015504cd06030205eb119aeee9db94d2c3a90b09b8d1b69457` |
| `src/lib.rs` | `02ba12780f76aa393dc8ffb629f776d5a8abb47264e5f18564d35f9c1f18a945` |
| `src/mobile.rs` | `8a3ad1c48e8f07467cee4b8e50d7cf64453a770af4b24998b8c63705325fa58c` |
| `src/models.rs` | `fab62109f7ac15e274c93b9ae9ce3c697e26c8d137cb243d6380a151dea2916a` |
