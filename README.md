# magenda

The rest of today's Outlook meetings in your terminal. Move to a meeting and press Enter to join it.

```text
 Fri Dec 4                                  as of 09:58
 ▌10:00-10:20  Team standup                      soon
  10:00-11:00  Workshop                    tentative
  10:30-11:00  Project sync
  13:00-13:30  1:1                           no link
```

magenda reads your calendar from Outlook's published ICS link, so it needs no app registration or admin consent.

## Install

magenda runs on Linux. It needs `secret-tool` (gnome-keyring) to store the link and `xdg-open` to open meetings.

```bash
cargo install --path .
```

## Setup

1. In Outlook on the web, open Settings, then Calendar, then Shared calendars.
2. Publish your calendar at **Can view titles and locations** and copy the ICS link.
3. Run `magenda` and paste the link. magenda stores it in your keyring.

Treat the link like a password. Anyone who has it can read your calendar.

## Use

| Key | Action |
|---|---|
| `↑` `↓` or `j` `k` | Move |
| `Enter` | Join the meeting (Zoom links open in the Zoom app) |
| `o` | Open Outlook |
| `r` | Refresh |
| `a` | Change the link |
| `q` | Quit |

The list refreshes every minute while it is open. To use magenda from anywhere, bind it to a hotkey in your window manager.

`magenda --dump YYYY-MM-DD` prints a day's meetings without opening the list.
