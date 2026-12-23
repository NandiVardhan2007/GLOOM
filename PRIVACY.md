# GLOOM privacy policy

Applies to GLOOM for Windows, versions after 2.8.2. Last updated: 23 December 2026.

GLOOM has no accounts, ads, analytics or tracking, and the GLOOM project runs no servers that receive your data. Some features do contact other companies' services, and GLOOM keeps some data on your PC. Both are listed below.

## Services GLOOM contacts

Like any internet connection, each of these shows the service your IP address.

| When | Service | What is sent |
|---|---|---|
| Weather is on (it is by default) | [Open-Meteo](https://open-meteo.com/en/terms) | The latitude and longitude to get the weather for, about every 30 minutes |
| Weather is on and you have not chosen a city | [ipapi.co](https://ipapi.co), then, if it fails, [freeipapi.com](https://freeipapi.com), [ipwho.is](https://ipwho.is) or [geojs.io](https://www.geojs.io) | Nothing beyond the connection itself; the service estimates your location from your IP address |
| You search for a city, for weather or the second clock | Open-Meteo | The text you type |
| About once a day, and when you check for or install an update | [GitHub](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement) | The GLOOM version you are running |
| You connect a calendar | The calendar server or link you enter | Your calendar username and app password, or the private link. GLOOM reads events and does not change them |
| You choose to send feedback while uninstalling | GitHub, in your browser | The reason, your comment and the GLOOM version. It becomes a public issue only if you submit it there |

To stop the weather and location requests, turn off **Weather Status** in Settings > Notch. To stop only the location lookup, choose a city. To stop the daily update check, turn off **Check for Updates Daily** in Settings > About; GLOOM then contacts GitHub only when you check for or install an update yourself, or turn pre-releases on or off.

GLOOM draws its windows with Microsoft Edge WebView2, a Windows component covered by the [Microsoft privacy statement](https://privacy.microsoft.com/privacystatement).

## Data kept on your PC

GLOOM does not upload any of this, apart from the uses listed above.

- **Clipboard history:** the last 30 pieces of text you copied, saved in a file encrypted for your Windows account. Other accounts cannot read it, but programs running under your account could. It is on by default. Text that an app marks as private, as many password managers do, is skipped. You can clear the history or turn the clipboard panel off.
- **Calendar:** passwords and private links are kept in Windows Credential Manager. Upcoming and recent events are cached in a file.
- **Settings:** your preferences, pinned apps, icons, weather city and last known location.
- **Shelf:** the list of items on the shelf, only if you turn on **Keep Shelf Items**.
- **Logs:** technical events and errors.

GLOOM also reads things only to show them to you, such as notifications (if you allow it in Windows), the media that is playing, sound levels, open windows and system status. It does not save the contents of your notifications.

If you turn on **Agent status**, GLOOM accepts status messages from programs on your own PC and adds its hooks to your Claude Code settings. It does not accept connections from other computers.

## Diagnostics report

GLOOM can create a report to help with troubleshooting. It is never sent automatically. It includes your Windows version, graphics card, monitors, settings and recent log. Settings that hold your location or calendar details are left out, but file paths may include your Windows username. Read it before you share it.

## Deleting your data

When you uninstall GLOOM, turn on **Also delete my settings, clipboard history and calendar logins** to remove this data for your Windows account. It is off by default, so your settings are kept if you reinstall.

If you use the portable version, disconnect your calendars in GLOOM first, then delete these folders:

- `%APPDATA%\com.nandu.gloom`
- `%LOCALAPPDATA%\com.nandu.gloom`

## Changes and questions

Changes to this policy are published in this file, and its history is public on GitHub. For questions, [open an issue](https://github.com/NandiVardhan2007/GLOOM/issues). Issues are public, so do not include private information.
