#!/usr/bin/env bash
# Write the winget manifests for a release: the three files a pull request
# to microsoft/winget-pkgs needs (under manifests/s/sha3shaboon/wexplorer/<version>/).
#
#   ci/winget.sh <version> <zip sha256> <repository> <out dir>
#
# The release job runs it and attaches the files to the release; submitting
# them to winget-pkgs is done by hand (see docs/DEPLOYMENT.md).
set -euo pipefail
version=$1
sha=$(printf '%s' "$2" | tr 'a-f' 'A-F')
repo=$3
out=$4
id="sha3shaboon.wexplorer"
url="https://github.com/$repo/releases/download/v$version/wexplorer-$version-windows-x64.zip"
mkdir -p "$out"

[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "bad version: $version" >&2; exit 1; }
[[ $sha =~ ^[0-9A-F]{64}$ ]] || { echo "bad sha256: $sha" >&2; exit 1; }

cat > "$out/$id.yaml" <<EOF
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.version.1.6.0.schema.json
PackageIdentifier: $id
PackageVersion: $version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.6.0
EOF

cat > "$out/$id.installer.yaml" <<EOF
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.installer.1.6.0.schema.json
PackageIdentifier: $id
PackageVersion: $version
MinimumOSVersion: 10.0.22621.0
InstallerType: zip
NestedInstallerType: exe
NestedInstallerFiles:
- RelativeFilePath: wexplorer-$version\\wexplorer-setup.exe
InstallModes:
- silent
UpgradeBehavior: install
ProductCode: wexplorer
AppsAndFeaturesEntries:
- DisplayName: wexplorer
  Publisher: wexplorer
  ProductCode: wexplorer
Installers:
- Architecture: x64
  Scope: user
  InstallerUrl: $url
  InstallerSha256: $sha
  InstallerSwitches:
    Silent: --install --user --quiet
    SilentWithProgress: --install --user --quiet
- Architecture: x64
  Scope: machine
  ElevationRequirement: elevatesSelf
  InstallerUrl: $url
  InstallerSha256: $sha
  InstallerSwitches:
    Silent: --install --quiet
    SilentWithProgress: --install --quiet
ManifestType: installer
ManifestVersion: 1.6.0
EOF

cat > "$out/$id.locale.en-US.yaml" <<EOF
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.defaultLocale.1.6.0.schema.json
PackageIdentifier: $id
PackageVersion: $version
PackageLocale: en-US
Publisher: wexplorer
PublisherUrl: https://github.com/$repo
PublisherSupportUrl: https://github.com/$repo/issues
PackageName: wexplorer
PackageUrl: https://github.com/$repo
License: MIT OR Apache-2.0
LicenseUrl: https://github.com/$repo#license
ShortDescription: A fast, native replacement for the Windows 11 shell, written in Rust.
Description: |-
  wexplorer replaces explorer.exe's taskbar, Start, desktop, quick settings,
  notifications, Alt+Tab, file manager and lock screen with native,
  GPU-drawn ones. It starts at your next sign-in, and Windows Explorer is one
  click away: right-click the taskbar, then Switch to Windows Explorer.
  Uninstalling gives the shell back to explorer.exe.
Moniker: wexplorer
Tags:
- shell
- taskbar
- start-menu
- file-manager
- explorer-replacement
ReleaseNotesUrl: https://github.com/$repo/releases/tag/v$version
Documentations:
- DocumentLabel: User guide
  DocumentUrl: https://github.com/$repo/blob/HEAD/docs/USER-GUIDE.md
- DocumentLabel: Troubleshooting
  DocumentUrl: https://github.com/$repo/blob/HEAD/docs/TROUBLESHOOTING.md
ManifestType: defaultLocale
ManifestVersion: 1.6.0
EOF

ls "$out"
