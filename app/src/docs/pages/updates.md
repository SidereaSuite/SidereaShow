---
title: Updates
group: Reference
order: 10
---
# Updates

Siderea Show can look for a new version and install it for you. New versions are published as releases on GitHub; the app finds them there.

## Checking for a new version

- **At the start.** When the app starts, a few seconds later it looks for a new version, at most once a day. You switch this off with **Check for updates automatically** in the About dialog. If the computer is offline, or the release page cannot be reached for another reason, this check says nothing; it tries again at the next start on another day.
- **By hand.** **Check for Updates…** looks at once, whenever you like. On a Mac it is in the menu **Siderea Show** and in the About dialog; on Windows and Linux it is in the About dialog (open it with **About** in the Help). The answer appears in the About dialog and, when you used the Mac menu, in the status bar: *Siderea Show is up to date.*, or *No update information could be fetched.* when the release page could not be reached (for example because you are offline).

## The dialog

When there is a new version, a dialog shows its number and what is new in it (the release notes). You have three choices:

- **Install and Restart** downloads the update, installs it and starts Siderea Show again. Siderea Show never changes your files, and an update does not either.
- **Later** closes the dialog. The automatic check offers the same version again the next day.
- **Skip This Version** closes the dialog and the automatic check does not mention this version again. A newer version is still offered. **Check for Updates…** always shows the newest version, skipped or not.

**Esc** also means Later. A version that **Check for Updates…** finds is shown at once, above the Help too; if you used the button in About, About closes for it (on Windows and Linux About is opened from the Help, which stays open behind the dialog). A version that the check at the start finds while Help or About is open is shown when you close them.

The update is checked against a signature before it is installed; a download that was changed on the way is refused.

## What each installation does

| Installation | Updates itself |
|---|---|
| macOS app | yes |
| Windows installer | yes |
| Windows portable ZIP | no |
| Linux AppImage | yes |
| Linux `.deb` package | no |

The app does not replace the `.deb` package (it belongs to your package manager) or the portable ZIP (it is only the program file). The dialog still tells you about the new version, with the address of the release page, where you download the new file and use it as before. If you want an app that updates itself on Linux, use the AppImage.
