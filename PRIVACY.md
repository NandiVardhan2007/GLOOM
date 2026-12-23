# GLOOM privacy policy

Applies to GLOOM for Windows. Last updated: 23 December 2026.

GLOOM has no accounts, ads, analytics or tracking, and the GLOOM project runs no servers that receive your data. Some features do contact other companies' services, and GLOOM keeps some data on your PC. Both are listed below.

## Services GLOOM contacts

Like any internet connection, each of these shows the service your IP address.

| When | Service | What is sent |
|---|---|---|
| Weather is on (it is by default) | [Open-Meteo](https://open-meteo.com/en/terms) | The latitude and longitude to get the weather for, about every 30 minutes |
| Weather is on and you have not chosen a city | [ipapi.co](https://ipapi.co), then, if it fails, [freeipapi.com](https://freeipapi.com), [ipwho.is](https://ipwho.is) or [geojs.io](https://www.geojs.io) | Nothing beyond the connection itself; the service estimates your location from your IP address |
| You search for a city, for weather or the second clock | Open-Meteo | The text you type |
| GLOOM starts | [Google Fonts](https://developers.google.com/fonts/faq/privacy) | A request for the Inter font, unless it is already cached |
| About once a day, and when you check for or install an update | [GitHub](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement) | The GLOOM version you are running |
| You connect a calendar | The calendar server or link you enter | Your calendar username and app password, or the private link. GLOOM reads events and does not change them |
| You choose to send feedback while uninstalling | GitHub, in your browser | The reason, your comment and the GLOOM version. It becomes a public issue only if you submit it there |

To stop the weather and location requests, turn off **Weather Status** in Settings > Notch. To stop only the location lookup, choose a city. There is currently no setting to turn off the daily update check or the font request.

GLOOM draws its windows with Microsoft Edge WebView2, a Windows component covered by the [Microsoft privacy statement](https://privacy.microsoft.com/privacystatement).

## Data kept on your PC

GLOOM does not upload any of this, apart from the uses listed above.

- **Clipboard history:** the last 30 pieces of text you copied, saved as a plain, unencrypted file. It is on by default. Text that an app marks as private, as many password managers do, is skipped. You can clear the history or turn the clipboard panel off.
- **Calendar:** passwords and private links are kept in Windows Credential Manager. Upcoming and recent events are cached in a file.
- **Settings:** your preferences, pinned apps, icons, weather city and last known location.
- **Shelf:** the list of items on the shelf, only if you turn on **Keep Shelf Items**.
- **Logs:** technical events and errors.

GLOOM also reads things only to show them to you, such as notifications (if you allow it in Windows), the media that is playing, sound levels, open windows and system status. It does not save the contents of your notifications.

If you turn on **Agent status**, GLOOM accepts status messages from programs on your own PC and adds its hooks to your Claude Code settings. It does not accept connections from other computers.

## Diagnostics report

GLOOM can create a report to help with troubleshooting. It is never sent automatically. It includes your Windows version, graphics card, monitors, settings and recent log, and may include your weather city and coordinates and your Windows username in file paths. Read it before you share it.

## Deleting your data

Uninstalling GLOOM leaves this data in place. To remove it, disconnect your calendars in GLOOM first, uninstall, then delete these folders:

- `%APPDATA%\com.nandu.gloom`
- `%LOCALAPPDATA%\com.nandu.gloom`

## Changes and questions

Changes to this policy are published in this file, and its history is public on GitHub. For questions, [open an issue](https://github.com/NandiVardhan2007/GLOOM/issues). Issues are public, so do not include private information.
