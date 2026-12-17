# Private alpha release

The release target stages files under `target/alpha`. Use full Xcode, Rust,
and the Sparkle **2.10.1** distribution tools. SwiftPM resolves the pinned
framework separately. Run `generate_keys --account com.muhanli.kangaroo` once
to create the signing key. Keep its private key in Keychain and back it up
outside this repository. Keep the same key and feed URL across updates. Losing
the key prevents these ad hoc builds from accepting updates.

Put the release settings in the gitignored `client/.env.alpha` file using
shell assignment syntax. The release script loads the file when present, and
assignments in it override inherited environment values.

```sh
VERSION=0.1.1
BUILD_NUMBER=2
FEED_URL=https://example.com/private/appcast.xml
SPARKLE_PUBLIC_KEY='public-key-from-generate_keys'
RELEASE_NOTES=/path/to/notes.html
SPARKLE_TOOLS=/path/to/Sparkle-2.10.1/bin
```

Run `make alpha-release` to stage the release or `make alpha-release help` to
list its parameters.

The optional `SPARKLE_PRIVATE_KEY_FILE` selects a private key file instead of
Keychain; never place that file in this repository. Increment the numeric build
number for every release. The script refuses to overwrite an existing staging
directory. It produces a DMG and a signed appcast with embedded release notes.
Upload the versioned DMG to the feed's HTTPS directory first, then replace the
appcast at `FEED_URL`. Keep the versioned download URL stable and give the
appcast a short cache lifetime. Sparkle verifies the signed feed and archive
before extraction. The app checks for updates from **Kangaroo → Check for Updates…**.

The build uses ad hoc signing. macOS Gatekeeper may require testers to approve
opening it in Privacy & Security. The release uses the build Mac's architecture.

On a second Mac with the matching architecture:

1. Download the `0.1.0` DMG and drag Kangaroo to Applications. Launch the copied app.
2. Finish profile setup and populate Postings and Applied.
3. Publish `0.1.1`. Check for updates, confirm that the release notes appear,
   start a scan, and choose **Install and Relaunch**. Confirm that running
   work finishes, the app relaunches as `0.1.1`, the same records are visible,
   and a new scan runs.
4. Check again at the latest version. Temporarily test an unreachable feed and
   a tampered copy of an update on a test feed to confirm the errors are visible.
5. If the installer cannot replace the app, choose **Check for Updates…** again
   and select **Download DMG**. Quit Kangaroo and replace the app in Applications,
   then confirm that the profile, postings and application history remain.
