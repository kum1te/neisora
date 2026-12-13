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
                    '-subj', '/CN=music.youtube.com', '-addext', 'subjectAltName=DNS:music.youtube.com',
                    '-addext', 'basicConstraints=critical,CA:FALSE', '-days', '1'],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    (root/'key.pem').chmod(0o600)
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
            if url.path == '/':
                data = b'ytcfg.set({"STS":20123,"INNERTUBE_CONTEXT":{"client":{"clientName":"WEB_REMIX","clientVersion":"1.fixture"}}});'
                self.send_response(200)
                self.send_header('Content-Length', str(len(data)))
                self.end_headers()
                self.wfile.write(data)
            elif url.path.startswith('/api/stats/'):
                if 'test_redirect' in parse_qs(url.query):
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
            assert body['videoId'] == 'abcdefghijk'
            assert body['playbackContext']['contentPlaybackContext']['signatureTimestamp'] == 20123
            response = {'videoDetails': {'videoId': 'abcdefghijk'}, 'playbackTracking': {
                name: {'baseUrl': 'https://s.youtube.com/api/stats/'+path+'?docid=abcdefghijk&ei=fixture'}
                for name, path in [('videostatsPlaybackUrl', 'playback'), ('videostatsWatchtimeUrl', 'watchtime')]}}
            response['playbackTracking']['youtubeRemarketingUrl'] = {'baseUrl': 'https://outside.invalid/not-requested'}
            if body['context']['client']['clientName'] == 'WEB_REMIX':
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
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
