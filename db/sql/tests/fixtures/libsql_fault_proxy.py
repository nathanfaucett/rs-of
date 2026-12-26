"""Forward fixture traffic to sqld and interrupt selected responses."""

import http.client
import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit


UPSTREAM = urlsplit(sys.argv[1])


class Proxy(BaseHTTPRequestHandler):
    def do_POST(self):
        mode, path = self.path[1:].split("/", maxsplit=1)
        body = self.rfile.read(int(self.headers["Content-Length"]))
        commit = path.endswith("/pipeline") and any(
            (request.get("stmt") or {}).get("sql", "").strip().rstrip(";").upper() == "COMMIT"
            or any(
                step["stmt"].get("sql", "").strip().rstrip(";").upper() == "COMMIT"
                for step in request.get("batch", {}).get("steps", [])
            )
            for request in json.loads(body)["requests"]
        )
        upstream = http.client.HTTPConnection(UPSTREAM.hostname, UPSTREAM.port, timeout=10)
        try:
            upstream.request("POST", "/" + path, body, {"Content-Type": "application/json"})
            response = upstream.getresponse()
            payload = response.read()
            if commit and mode == "drop":
                self.close_connection = True
                return
            if commit and mode == "delay":
                time.sleep(2)
            self.send_response(response.status)
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)
        finally:
            upstream.close()

    def log_message(self, _format, *_args):
        pass


with ThreadingHTTPServer(("127.0.0.1", 0), Proxy) as proxy:
    print(proxy.server_port, flush=True)
    proxy.serve_forever()
