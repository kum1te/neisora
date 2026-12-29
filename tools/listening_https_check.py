"""Test the real native HTTP reporting path against loopback TLS, never YouTube.

Requires openssl and the normal Rust build dependencies. Credentials and payloads
are synthetic. A temporary certificate is trusted only by this Rust test client;
production TLS, endpoint validation and redirect rules are unchanged.
"""
import http.server
import json
import os
from pathlib import Path
import ssl
import subprocess
import tempfile
import threading
from urllib.parse import parse_qs, urlsplit

with tempfile.TemporaryDirectory(prefix='neisora-listening-https-') as temporary:
    root = Path(temporary)
    root.chmod(0o700)
    subprocess.run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes',
                    '-keyout', str(root/'key.pem'), '-out', str(root/'cert.pem'),
                    '-subj', '/CN=music.youtube.com', '-addext', 'subjectAltName=DNS:music.youtube.com,DNS:www.youtube.com',
                    '-addext', 'basicConstraints=critical,CA:FALSE', '-days', '1'],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    (root/'key.pem').chmod(0o600)
    playback_fixture = False
    records = []
    (root/'requests.json').write_text('[]')
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass
        def record(self, body=None):
            url = urlsplit(self.path)
            records.append({'path': url.path, 'query': parse_qs(url.query),
                            'authenticated': 'synthetic-fixture-only' in self.headers.get('Cookie', '')
                                and self.headers.get('Authorization', '').startswith('SAPISIDHASH '),
                            'body': body})
            (root/'requests.json').write_text(json.dumps(records))
            return url
        def do_GET(self):
            url = self.record()
            if url.path == '/s/player/fixture/base.js':
                assert not self.headers.get('Cookie') and not self.headers.get('Authorization')
                data = b'var config = {signatureTimestamp: 20234};'
                self.send_response(200)
                self.send_header('Content-Length', str(len(data)))
                self.end_headers()
                self.wfile.write(data)
            elif url.path == '/':
                if playback_fixture:
                    data = b'ytcfg.set({"PLAYER_JS_URL":"/s/player/fixture/base.js","INNERTUBE_CONTEXT":{"client":{"clientName":"WEB_REMIX","clientVersion":"1.fixture","browserName":"Chrome","platform":"DESKTOP"}}});'
                else:
                    data = b'ytcfg.set({"STS":20123,"INNERTUBE_CONTEXT":{"client":{"clientName":"WEB_REMIX","clientVersion":"1.fixture"}}});'
                self.send_response(200)
                self.send_header('Content-Length', str(len(data)))
                self.end_headers()
                self.wfile.write(data)
            elif url.path.startswith('/api/stats/'):
                if 'ambiguous' in parse_qs(url.query):
                    self.send_response(200)
                elif 'test_redirect' in parse_qs(url.query):
                    self.send_response(302)
                    self.send_header('Location', 'https://outside.invalid/never-send-credentials')
                else:
                    self.send_response(204)
                self.end_headers()
            else:
                self.send_error(404)
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            self.record(body)
            if playback_fixture:
                client = body['context']['client']
                assert body['videoId'] == 'abcdefghijk'
                assert body['playbackContext']['contentPlaybackContext']['signatureTimestamp'] == 20234
                if self.headers['Host'] == 'www.youtube.com':
                    assert not self.headers.get('Cookie') and not self.headers.get('Authorization')
                    assert client['clientName'] == 'VISIONOS'
                else:
                    assert self.headers['Host'] == 'music.youtube.com' and records[-1]['authenticated']
                response = {'playabilityStatus': {'status': 'UNPLAYABLE', 'reason': 'private-fixture'}}
                if client['clientName'] == 'ANDROID_MUSIC':
                    assert 'browserName' not in client and 'platform' not in client
                    response = {'playabilityStatus': {'status': 'OK'}, 'videoDetails': {'videoId': 'abcdefghijk'},
                                'streamingData': {'adaptiveFormats': [{'itag': 140, 'mimeType': 'audio/mp4',
                                    'url': 'https://fixture.googlevideo.com/videoplayback?fixture=private'}]}}
                data = json.dumps(response).encode()
                self.send_response(200)
                self.send_header('Content-Type', 'application/json')
                self.send_header('Content-Length', str(len(data)))
                self.end_headers()
                self.wfile.write(data)
                return
            if body.get('query') == 'Artist Synthetic':
                assert body.get('params') and records[-1]['authenticated']
                row = {'title': 'Synthetic', 'subtitle': 'Artist', 'lengthText': '2:00',
                       'navigationEndpoint': {'watchEndpoint': {'videoId': 'abcdefghijk'}},
                       'thumbnail': {'thumbnails': [{'url': 'https://lh3.googleusercontent.com/fixture=w90-h90'}]}}
                data = json.dumps({'musicShelfRenderer': {'contents': [{'musicResponsiveListItemRenderer': row}]}}).encode()
                self.send_response(200)
                self.send_header('Content-Length', str(len(data)))
                self.end_headers()
                self.wfile.write(data)
                return
            if body.get('browseId') == 'FEmusic_history':
                assert records[-1]['authenticated']
                row = {'title': {'simpleText': 'Synthetic'}, 'subtitle': 'Artist', 'navigationEndpoint': {'browseEndpoint': {'browseId': 'MPREfoo'}},
                       'overlay': {'musicPlayButtonRenderer': {'playNavigationEndpoint': {'watchEndpoint': {'videoId': 'abcdefghijk'}}}}}
                data = json.dumps({'musicShelfRenderer': {'contents': [{'musicResponsiveListItemRenderer': row}]}}).encode()
                self.send_response(200)
                self.send_header('Content-Length', str(len(data)))
                self.end_headers()
                self.wfile.write(data)
                return
            assert body['videoId'] in ('abcdefghijk', 'partial0001')
            assert body['playbackContext']['contentPlaybackContext']['signatureTimestamp'] == 20123
            response = {'videoDetails': {'videoId': 'abcdefghijk'}, 'playbackTracking': {
                name: {'baseUrl': 'https://s.youtube.com/api/stats/'+path+'?docid=abcdefghijk&ei=fixture'}
                for name, path in [('videostatsPlaybackUrl', 'playback'), ('videostatsWatchtimeUrl', 'watchtime')]}}
            response['playbackTracking']['youtubeRemarketingUrl'] = {'baseUrl': 'https://outside.invalid/not-requested'}
            if body['videoId'] == 'partial0001':
                response['videoDetails']['videoId'] = 'partial0001'
                response['playbackTracking'] = {'videostatsPlaybackUrl': {
                    'baseUrl': 'https://s.youtube.com/api/stats/playback?docid=partial0001'}}
            elif body['context']['client']['clientName'] == 'WEB_REMIX':
                response = {'playabilityStatus': {'status': 'UNPLAYABLE'}}
            data=json.dumps(response).encode()
            self.send_response(200)
            self.send_header('Content-Length', str(len(data)))
            self.send_header('Content-Type', 'application/json')
            self.end_headers()
            self.wfile.write(data)
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(root/'cert.pem', root/'key.pem')
    server.socket = tls.wrap_socket(server.socket, server_side=True)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        env = os.environ | {'NEISORA_LISTENING_TLS_FIXTURE': str(root),
                            'NEISORA_LISTENING_TLS_PORT': str(server.server_address[1])}
        subprocess.run(['cargo', 'test', '--locked', '--manifest-path', 'src-tauri/Cargo.toml',
                        '-p', 'neisora-player', 'listening::tests::https_contract', '--', '--ignored', '--nocapture'],
                       env=env, check=True, timeout=180)
        records.clear()
        playback_fixture = True
        subprocess.run(['cargo', 'test', '--locked', '--manifest-path', 'src-tauri/Cargo.toml',
                        '-p', 'neisora-player', '--features', 'native-only-extractor,native-mpv,linux-mpris',
                        'player::tests::https_player_fallback', '--', '--ignored', '--nocapture'],
                       env=env, check=True, timeout=180)
        assert [r['body']['context']['client']['clientName'] for r in records if r['body']] == [
            'VISIONOS', 'WEB_REMIX', 'VISIONOS', 'WEB_REMIX', 'ANDROID_MUSIC']
        assert sum(r['path'].endswith('/base.js') for r in records) == 1
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
