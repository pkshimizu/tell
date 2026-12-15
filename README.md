# tell

<div align="center">
  <img src="assets/icon.png" alt="tell Logo" width="128" height="128">
  <h3>Your Personal GitHub Assistant</h3>
  <p>tell automatically collects and monitors information that matters to you from GitHub</p>
  <p>
    <a href="https://slint.dev"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" alt="Made with Slint" height="60"></a>
  </p>
</div>

## ✨ Features

tell is a desktop application that helps you stay on top of your GitHub activities without constantly checking your browser.

### 📋 Main Features

- **📊 Pull Request Dashboard**: View all open pull requests at a glance
- **🔄 Real-time Updates**: Automatically refreshes with configurable intervals (1-15 minutes)
- **👤 Smart Filtering**: See only PRs where you're involved (author, assignee, or reviewer)
- **🏢 Multi-Repository Support**: Monitor multiple repositories from different organizations
- **🔀 Sorting Options**: Sort PRs by creation date, update date, or author
- **✅ Check Status Display**: View CI/CD check results directly in the PR list
- **🌿 Branch Information**: See source and target branch names for each PR
- **⏰ Time-based Coloring**: Visual indicators for PR update times
- **🌙 Dark/Light Mode**: Switch between themes or follow system preference
- **💾 Window State Persistence**: Remember window position and size across sessions
- **🎯 Onboarding Guide**: Helpful guidance for new users to get started

## 📸 Screenshots

### Light Mode

<img width="1012" alt="tell Application Screenshot - Light Mode" src="docs/images/capture_light.png" />

### Dark Mode

<img width="1012" alt="tell Application Screenshot - Dark Mode" src="docs/images/capture_dark.png" />

## 📥 Installation

See the [tell website](https://tell.noncore.net/) for an overview and the download links.

### Mac App Store

The Mac App Store version is **coming soon**. It is installed and updated through the App Store.

Before choosing it, note the differences from the version on GitHub Releases:

- **The two versions do not share settings.** The Mac App Store version runs in the App Sandbox
  and keeps its settings in `~/Library/Containers/net.noncore.tell/`. Register your GitHub accounts
  and select the repositories again.
- **It cannot import the settings of the Electron version.** The App Sandbox does not allow it to
  read them, so [Upgrading from the Electron Version](#upgrading-from-the-electron-version-v02x-or-earlier)
  applies only to the version on GitHub Releases.
- **You cannot install both versions on the same Mac at the same time.** They have the same bundle
  ID (`net.noncore.tell`). Uninstall one before installing the other.

### Download a Release

Get the latest binaries from the [GitHub Releases](https://github.com/pkshimizu/tell/releases) page.

- **macOS** (Universal: Intel & Apple Silicon)
  - **Installer (recommended)**: Download `tell-osx-Setup.pkg`, open it and follow the installer.
    tell is installed in the `Applications` folder.
  - **Portable**: Download `tell-osx-Portable.zip`, unzip it and move `tell.app` to the
    `Applications` folder.
- **Windows** (x64)
  - **Installer (recommended)**: Download `tell-win-Setup.exe` and run it. tell is installed in
    `%LocalAppData%\tell` and added to the Start menu.
  - **Portable**: Download `tell-win-Portable.zip`, unzip it anywhere and run `tell.exe`.

### Upgrading from the Electron Version (v0.2.x or Earlier)

tell v0.3.0 and later are a rewrite in Rust + [Slint](https://slint.dev). The Electron version
(v0.2.x or earlier) cannot update itself to the new version, so install it by hand once. This
section applies to the version on GitHub Releases; the Mac App Store version does not import the
settings of the Electron version (see [Mac App Store](#mac-app-store)).

1. **Uninstall the Electron version.**
   - **macOS**: Quit tell and move `tell.app` from the `Applications` folder to the Trash.
   - **Windows**: Quit tell and uninstall it from **Settings → Apps → Installed apps**.
2. **Install the new version** as described in [Download a Release](#download-a-release).
3. **Launch tell.** On the first launch, tell imports the settings of the Electron version: your
   GitHub accounts and their Personal Access Tokens, the selected repositories, the theme and the
   pull request list settings. Uninstalling the Electron version keeps its settings folder
   (`~/Library/Application Support/tell` on macOS, `%APPDATA%\tell` on Windows), so you do not need
   to enter your tokens again. The window position is not imported. If an account has no token
   saved, update its token in **Settings → GitHub → Update Token**.

Notes:

- **Windows**: The two versions are installed in different folders (the Electron version in
  `%LocalAppData%\Programs\tell`, the new version in `%LocalAppData%\tell`). If you do not uninstall
  the Electron version, both stay installed.
- **The Electron version keeps failing to check for updates.** Releases from v0.3.0 on do not
  include the update files of the Electron version (`latest.yml` / `latest-mac.yml`), so it cannot
  find a new version. Uninstall it and install the new version by hand.
- tell keeps the Electron version's settings folder as it is. After you have checked that your
  settings were imported, you can delete it.

### Updates

tell installed from GitHub Releases updates itself with [Velopack](https://velopack.io). It checks
for a new version 10 seconds after launch, every 6 hours, and when you click **Check for updates**
in **Settings → General**. A new version is downloaded in the background, and tell asks you to
restart: choose **Restart now** to update immediately, or **Later** to install it when you quit
tell. When updating from the previous version, only the difference is downloaded.

- **The Mac App Store version** does not use Velopack. It is updated through the App Store, and
  **Settings → General** says so.
- **Builds from source** (`cargo run`, `cargo build`) do not receive updates. The reason is shown in
  **Settings → General**.

### Build from Source

#### Prerequisites

- [Git](https://git-scm.com/)
- [rustup](https://rustup.rs/). The Rust version is pinned in `rust-toolchain.toml` and installed
  automatically the first time you run `cargo`
- **macOS**: Xcode Command Line Tools (`xcode-select --install`)
- **Windows**: Visual Studio Build Tools with the C++ workload and the Windows SDK

1. **Clone the repository**

   ```bash
   git clone https://github.com/pkshimizu/tell.git
   cd tell
   ```

2. **Build and run**

   ```bash
   # Run a development build
   cargo run

   # Build a release binary (target/release/tell, or tell.exe on Windows)
   cargo build --release
   ```

3. **macOS: assemble `tell.app`** (unsigned)

   ```bash
   packaging/macos/build-app.sh
   open target/macos/tell.app
   ```

See [CONTRIBUTING.md](CONTRIBUTING.md) for building the release packages.

## 🚀 Getting Started

### Initial Setup

1. **Launch tell** from your applications menu
2. **Configure GitHub Integration**:
   - Click on the Settings icon in the sidebar
   - Navigate to GitHub settings

### GitHub Personal Access Token Setup

To use tell, you need to create a GitHub Personal Access Token:

1. **Go to GitHub Settings**:
   - Click your profile picture on GitHub
   - Select "Settings" → "Developer settings" → "Personal access tokens" → "Tokens (classic)"

2. **Create New Token**:
   - Click "Generate new token" → "Generate new token (classic)"
   - Give your token a descriptive name (e.g., "tell Desktop App")
   - Select expiration (we recommend 90 days for security)
   - Select the following scopes:
     - `repo` (Full control of private repositories)
     - `read:org` (Read org and team membership)
     - `read:user` (Read user profile data)

3. **Copy the Token**:
   - Copy the generated token immediately (you won't be able to see it again)
   - Paste it into tell's GitHub settings

4. **Select Repositories**:
   - Choose which repositories you want to monitor
   - tell will start fetching pull request information

### Using tell

#### Viewing Pull Requests

- The home screen displays all open pull requests from your selected repositories
- PRs are grouped by repository for easy navigation
- Each PR shows:
  - Title and creation/update times
  - Author information
  - Assignees
  - Reviewers with their review status

#### Filtering and Sorting Options

- **"Only my PRs"**: Toggle this to see only PRs where you're involved
- **Sort by**: Choose to sort by creation date, update date, or author
- **Sort order**: Switch between ascending and descending order
- **Refresh**: Manually refresh the PR list at any time
- **Auto-reload indicator**: Progress bar shows time until next automatic refresh

#### Theme Settings

- Navigate to Settings to switch between Light mode, Dark mode, or System preference

#### Token Management

- **Update Token**: Update your Personal Access Token when it expires
- **Delete Account**: Remove a GitHub account from tell when needed

## 🔧 Troubleshooting

### Common Issues

#### "Authentication Failed" Error

- If your token has expired, tell will prompt you to update it
- Click "Update Token" in the dialog or go to Settings → GitHub
- Ensure the token has the required permissions
- You can also delete and re-add the account if needed

#### Pull Requests Not Showing

- Check that repositories are selected in settings
- Verify you have access to the repositories
- Try clicking the refresh button

#### Application Won't Start

- **Windows**: Check Windows Defender or antivirus settings
- **macOS**: Released builds (`.pkg` and the portable ZIP) are signed and notarized, so no extra
  step is needed. If you built the app from source, the app is unsigned — allow it in
  System Settings → Privacy & Security.

### Getting Help

If you encounter issues:

1. Check the [FAQ](https://github.com/pkshimizu/tell/wiki/FAQ)
2. Search [existing issues](https://github.com/pkshimizu/tell/issues)
3. Create a [new issue](https://github.com/pkshimizu/tell/issues/new) with details about your problem

## 🤝 Contributing

We welcome contributions! If you're interested in improving tell, please see our [Contributing Guide](CONTRIBUTING.md) for development setup and guidelines.

## 📝 License

tell is open source software licensed under the MIT License. See the LICENSE file for more details.

## 🙏 Acknowledgments

- Built with [Rust](https://www.rust-lang.org/) and [Slint](https://slint.dev) (used under the
  Slint Royalty-free License 2.0)
- In-app updates powered by [Velopack](https://velopack.io)
- Includes a modified copy of [winit](https://github.com/rust-windowing/winit) 0.30.13 (Apache License
  2.0) in `third_party/winit`, with the macOS private API calls removed (see
  `third_party/winit/TELL-PATCHES.md`)
- Icons from [Material Design Icons](https://fonts.google.com/icons) (Apache License 2.0)
- The bell in the app icon is from [Phosphor Icons](https://phosphoricons.com)
  (Copyright (c) 2023 Phosphor Icons, [MIT License](https://github.com/phosphor-icons/core/blob/main/LICENSE))

---

<div align="center">
  Made with ❤️ by the tell team
  <br>
  <a href="https://github.com/pkshimizu/tell">GitHub</a> •
  <a href="https://github.com/pkshimizu/tell/issues">Issues</a> •
  <a href="https://github.com/pkshimizu/tell/discussions">Discussions</a>
</div>
