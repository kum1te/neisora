# neisora 2.0.3 RC2

Includes the changes from [RC1](CHANGELOG-2.0.3-rc.1.md).

- RC1 could mistake a temporary YouTube player error for an access restriction and skip immediately. The client now distinguishes player errors, unavailable tracks, offline broadcasts, sign-in requests and rate limits.
- Temporary failures get up to three attempts to open a track. The player displays the retry number, requests a fresh stream and refreshes the YouTube player configuration after the first extraction failure.
- An interrupted stream gets up to three recovery attempts per play, resuming from the last position. Changing tracks cancels the wait. Fixed a race that could lose early stream termination events.
- Failed tracks advance without reporting a manual skip. Offline broadcasts can advance immediately. Automatic advance stops after three consecutive failed opens. Sign-in requests and rate limits stop playback immediately with an explanation.

Local CachyOS build. Synthetic tests cannot establish availability for a particular account.
