# Uploading to YouTube

**File > Upload to YouTube...** uploads any video. **Upload to YouTube when it
finishes** in the export window opens the same form while the export runs, and
the finished export has an **Upload to YouTube** button.

The form sets the title, description, tags, category, thumbnail, visibility and
YouTube's declarations. **Schedule** uploads the video as private, and YouTube
makes it public at the chosen time: the computer can be off by then.
The upload carries on after a lost connection, but not after Frametane closes.

## Connecting a channel, once

YouTube forbids open source apps to include a key of their own, so each person
makes one. It is free, and in Google's Personal mode it works only for the
account that made it.

1. Open <https://console.cloud.google.com/auth/overview/personal> with the
   Google account of the channel, choose the application type **Desktop app** and
   download the JSON file.
2. Open <https://console.cloud.google.com/apis/library/youtube.googleapis.com>,
   check that the same project is selected, and press **Enable**.
3. Choose the downloaded file in Frametane, then **Sign in with Google**.

Google allows 100 uploads a day by default.

## Privacy

Frametane uses YouTube API Services. It asks for two permissions: to upload
videos, and to read the channel, of which it only keeps the name. The key, the
sign-in, the channel's name and the last form are stored in
`%APPDATA%\frametane\youtube` (`~/.config/frametane/youtube` on Linux). On Windows
the file is encrypted for the current user. Everything is sent straight to
Google and to nobody else.

**Sign out** deletes the sign-in and revokes it at Google; it can also be revoked
at <https://myaccount.google.com/connections>. Uploading is subject to the
[YouTube Terms of Service](https://www.youtube.com/t/terms) and the
[Google Privacy Policy](http://www.google.com/policies/privacy).
