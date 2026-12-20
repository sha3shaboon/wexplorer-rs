# Media online manual test plan

These checks cover the *Online* part of `wex-media.exe`: accounts, YouTube,
downloads and the Spotify remote. CI automates the starred (★) items with a
stand-in yt-dlp and no network; its screenshots and `report.json` are in the
`selftest-media` folder of the `selftest-results` artifact. The rest need a
PC on the internet, your own client IDs and, for Spotify, a Premium account.

## Client IDs (once)
- Google: in the Google Cloud console, create a project, enable *YouTube
  Data API v3*, make an OAuth client of type *Desktop app*, and copy its
  client ID and secret.
- Spotify: in the Spotify developer dashboard, create an app, add the
  redirect URI shown on Media's Accounts page
  (`http://127.0.0.1:43821/callback`), tick *Web API*, and copy the client ID.

## Accounts
- [ ] ★ The Accounts page shows the yt-dlp card, the Google card and the Spotify card; secret fields are masked.
- [ ] Typing the IDs and leaving a field saves them; they are still there after restarting Media.
- [ ] ★ `%LOCALAPPDATA%\wexplorer\media-accounts.dat` is not readable text (DPAPI), and another Windows account can't use it.
- [ ] *Sign in with Google* opens the browser; after allowing, the page says "Signed in" and the card shows the channel name.
- [ ] *Sign in with Spotify* does the same and shows the profile name.
- [ ] Denying access in the browser leaves the account signed out with a message.
- [ ] An hour later (expired token) the pages still load: the token is refreshed silently.
- [ ] *Sign out* forgets the account; the YouTube page goes back to search only.

## yt-dlp
- [ ] Without yt-dlp, the YouTube page shows *Install yt-dlp*; clicking it downloads it with progress into `%LOCALAPPDATA%\wexplorer\tools`.
- [ ] ★ The Accounts page shows the found yt-dlp's version.
- [ ] *Update* runs yt-dlp's own update and shows the new version.
- [ ] A yt-dlp already on `PATH` is found without installing.

## YouTube
- [ ] ★ Searching lists videos with thumbnails, channel, length and views.
- [ ] Signed in: *Subscriptions*, *Playlists* and *Liked* list your own; a channel opens its uploads, a playlist its videos.
- [ ] ★ A video plays in Media's own player with sound (no browser, no web view); ★ its subtitles show.
- [ ] ★ The quality chip lists the heights the video offers; ★ choosing *Audio only* keeps playing from the same point without a picture.
- [ ] Seeking, speed, the mini player, media keys and the lock screen controls work for a YouTube video.
- [ ] Next/previous walk the list the video came from.
- [ ] Pasting a YouTube link in the search box plays it.
- [ ] Pulling the network cable while playing pauses on the buffer and resumes when it is back; closing Media while it waits closes at once.

## Downloads
- [ ] ★ The download button on a video offers video and sound only; ★ a video download ends as an MP4 in Videos; ★ a sound download as an M4A in the music folder.
- [ ] The Downloads page shows progress, speed and time left; the rail counts running downloads.
- [ ] Pause stops a download; resume carries on from where it was, not from zero.
- [ ] Cancel removes the job and its part files.
- [ ] *Download link* takes a pasted link; *Clear finished* removes done and failed jobs.
- [ ] A downloaded song appears in the music library with its title and cover.
- [ ] A finished download's folder button opens its folder with the file.

## Spotify
- [ ] ★ Signed out, the Spotify page asks to sign in on the Accounts page.
- [ ] Signed in with the Spotify app open on any device: the card shows the playing song, artist, cover and progress.
- [ ] Play/pause, previous, next, shuffle, repeat and the volume slider change what the device does within a second or two.
- [ ] The device pill lists your devices; choosing one moves playback there.
- [ ] *Playlists*, *Liked songs* and *Albums* list your library; clicking a song or playlist plays it on the active device.
- [ ] Search finds songs, albums and playlists; a playlist or album opens its songs.
- [ ] With no active device, playing says to open Spotify on a device or choose one.
- [ ] On a free account, the controls show Spotify's own answer (Premium required).

## Look and access
- [ ] ★ Each online page in light and ★ dark matches the rest of Media.
- [ ] ★ Narrator reads the rail entries, the rows and the buttons on each online page.
- [ ] Surface mode: the rows and buttons are finger-sized.
