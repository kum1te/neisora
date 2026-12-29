# neisora 2.0.3 RC4

Includes [RC3](CHANGELOG-2.0.3-rc.3.md).

- When Music omits STS, look for signatureTimestamp in its current player script before the first player request. Cache the value with the session configuration. Script failure still permits a request without the optional timestamp.
- On retry, a connected account can use the Music mobile fallback after a web response of UNPLAYABLE, ERROR or OK without audio formats. Desktop browser fields are excluded from the mobile client context. Login requests and offline broadcasts stop this fallback.
- Diagnostic events now identify player_timestamp, public_player, music_web and music_mobile. Distinguish unplayable, player_error, missing_audio_formats and provider_rejected without exposing response bodies, track IDs or signed URLs.

The local HTTPS fixture in tools/listening_https_check.py tests script timestamps, web rejection and audio format selection from the fallback response with a synthetic account. Live account availability remains unverified.
