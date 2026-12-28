# M28 manual test plan: the lock screen

wexplorer's lock screen covers Windows' own when a session locks: the
clock and date, what's playing with its controls, which apps have
notifications waiting (app and count only, never what they say), and
battery and network. A key, a click or a swipe up shows wexplorer's
password box. The password goes to Windows through wexplorer's
credential provider, and Windows' answer comes back ("wrong password",
"locked out"). The PIN and Windows' other sign-in options (Hello, a
security key, another user) are Windows' own screens, one tap away.

It looks like the desktop: the shell saves its wallpaper, the colour it
picked from it and light or dark mode to `look.txt` beside the config
file, and the lock screen draws that wallpaper with the same glass islands
as the widgets (blurred behind the sign-in). Without a saved look it uses
Windows' wallpaper; high contrast draws it plain.

How it fits together:

- `wex-lock.exe --service` is the `WexLock` service (LocalSystem). When
  a session locks and the lock screen is on for that account, it starts
  `wex-lock --secure` on the session's secure desktop, over Windows'
  own lock screen, with that account's config. It ends it on unlock.
- `wex_credprov.dll` is a credential provider. Windows' sign-in screen
  loads it only while the lock screen is on for someone. It shows no tile
  of its own until the curtain sends it a password over a pipe that only
  LocalSystem may open. Then it offers one tile that signs in at once.
- While it is on, the policy that hides Windows' own lock screen
  curtain is set, so leaving wexplorer's lands on Windows' sign-in
  rather than on a second curtain. wexplorer undoes only a policy it set
  itself; one an administrator set stays as it was.

Nothing here can keep anyone out. If the curtain stops, crashes, or
can't reach the provider, Windows' own sign-in is right underneath. No
password is written to a log or kept: what was typed is wiped once it
has been handed on.

CI automates the starred (★) items:

- ★ `wex-lock --selftest DIR` runs the curtain in preview with sample
  media and notifications. It checks the password box, the PIN and
  options hand-offs, the swipe, what screen readers see, and Arabic. CI
  gives it the desktop's look (Liquid and its colour) and checks that the
  wallpaper is drawn. Then the desktop's look turns dark, and it checks
  that the lock screen follows with the dark picture, and takes the
  curtain, sign-in and a wrong password again in dark, in English and
  Arabic.
- ★ The service installs, runs as LocalSystem and goes away. CI also
  switches the lock screen on and off on the runner: the provider is
  listed and Windows' curtain hidden while it is on, and both go back
  when it is off.
- ★ `wex-lock --provider-check DIR`, run as LocalSystem from a
  scheduled task, drives `wex_credprov.dll` the way Windows' sign-in
  does, without locking anything. It checks that the provider:
  - takes only the unlock scenario;
  - has no tile until a password arrives, then one that signs in at once;
  - builds an unlock request for the right account;
  - sends a "wrong password" answer back to the curtain's side.
- ★ The setup test checks that the service and the provider are
  installed, off until switched on, and removed on uninstall.

CI never locks its runner. A real lock and unlock needs a PC or a VM,
which the rest of this plan covers.

## Before you start

- A VM is best. Know the account's password, and have a second way in
  (another administrator account, or a VM snapshot).
- Install wexplorer for everyone (`wexplorer-setup.exe`, *For
  everyone*).
- `%ProgramData%\wexplorer\wex-lockd.log` (the service),
  `wex-lock.log` (the curtain) and `wex-credprov.log` (the provider)
  say what happened. None of them holds a name or a password.

## Preview

1. `wex-lock --preview`: the curtain shows on your desktop with the time,
   the date and a line that says nothing is locked. Esc closes it.
2. A key, a click, or dragging the curtain up shows the password box.
   Back or Esc returns to the curtain. After 30 s without input it
   goes back on its own.
3. Settings › Shell › Lock screen: turn media, notifications, and
   battery and network off one by one; the preview leaves each out.

## Switching it on

1. Settings › Shell › Lock screen › *wexplorer's lock screen*: on.
   Within a few seconds `wex-lockd.log` says it was switched on, and the
   provider is listed for Windows' sign-in.
2. Win+L: wexplorer's curtain shows, in your theme, with your clock
   and media. Windows' own curtain doesn't show behind it.
3. Switch it off and press Win+L again: Windows' own lock screen, as
   before. `HKLM\SOFTWARE\Policies\Microsoft\Windows\Personalization`
   is back as it was.

## Signing in

1. Lock, press a key, type the right password, Enter: the session
   unlocks. "Signing in…" shows while Windows checks it.
2. A wrong password: the box says so and clears; you can try again.
3. Enough wrong passwords to lock the account out (if a policy sets a
   threshold): the box says the account is locked out.
4. *PIN* (shown only when a Windows Hello PIN is set up): Windows' own
   PIN box. Signing in there unlocks. With a PIN set up, typing a digit
   on the curtain goes straight to it, and so does any key when *Start
   with the PIN* is on.
5. *Sign-in options*: Windows' own sign-in screen, with every option
   Windows offers (another user too).
6. Media keys and the play, pause, next and previous buttons work on the
   curtain without signing in.

## Things that must not happen

1. Kill `wex-lock.exe` while locked (from a second session, as
   administrator): the service starts it again, at most twice. After
   that, Windows' own sign-in shows. You can always sign in.
2. Stop the `WexLock` service while locked: Windows' own sign-in
   shows.
3. Rename `wex_credprov.dll` and lock: typing a password leaves the
   curtain for Windows' own sign-in, where the password works.
4. The logs never hold the password or the account name.
5. Uninstall wexplorer: the lock screen, the service and the provider
   are gone, and Windows' own lock screen is back.

## Known limits

- An account signed in with a Microsoft account unlocks with that
  account's password. If Windows refuses it from wexplorer's box,
  *Sign-in options* is Windows' own sign-in, where it works.
- A Windows Hello PIN, face or fingerprint is always Windows' own
  screen: only Windows checks them.
- The offline ISO tools don't add the lock screen yet; install for
  everyone with `wexplorer-setup.exe` on the running system.
