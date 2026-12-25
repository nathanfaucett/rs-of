"""Run the S3 integration tests against a disposable Moto service."""

import os
import socket
import subprocess
import threading
import time

import boto3
from moto.server import DomainDispatcherApplication, create_backend_app
from werkzeug.serving import make_server


class Faults:
    def __init__(self, app):
        self.app = app
        self.seen = set()
        self.lock = threading.Lock()

    def __call__(self, environ, start_response):
        path = environ["PATH_INFO"]
        parts = path.split("/")
        fault = parts[2] if len(parts) > 2 else ""
        method = environ["REQUEST_METHOD"]
        with self.lock:
            first = (method, path) not in self.seen
            self.seen.add((method, path))

        if first and method == "PUT" and fault == "abort-put":
            environ["wsgi.input"].read(1)
            environ["werkzeug.socket"].shutdown(socket.SHUT_RDWR)
            start_response("503 Service Unavailable", [("Content-Length", "0")])
            return []

        if first and method == "PUT" and fault == "lose-put-response":
            response = self.app(environ, start_response)
            time.sleep(2)
            return response

        response = self.app(environ, start_response)
        if first and method == "GET" and fault in ("abort-get", "stall-get"):
            def interrupted_body():
                try:
                    for chunk in response:
                        if chunk:
                            yield chunk[:1]
                            if fault == "stall-get":
                                time.sleep(2)
                                yield chunk[1:]
                            break
                finally:
                    if hasattr(response, "close"):
                        response.close()

            return interrupted_body()
        return response


def main():
    app = Faults(DomainDispatcherApplication(create_backend_app))
    server = make_server("127.0.0.1", 0, app, threaded=True)
    thread = threading.Thread(target=server.serve_forever)
    thread.start()
    config = {
        "AWS_ACCESS_KEY_ID": "moto-test-access",
        "AWS_SECRET_ACCESS_KEY": "moto-test-secret",
        "AWS_REGION": "us-east-1",
        "AWS_ENDPOINT": f"http://127.0.0.1:{server.server_port}",
        "AWS_BUCKET": "offs-content-test",
        "AWS_ALLOW_HTTP": "true",
    }
    try:
        client = boto3.client(
            "s3",
            endpoint_url=config["AWS_ENDPOINT"],
            region_name=config["AWS_REGION"],
            aws_access_key_id=config["AWS_ACCESS_KEY_ID"],
            aws_secret_access_key=config["AWS_SECRET_ACCESS_KEY"],
        )
        client.create_bucket(Bucket=config["AWS_BUCKET"])
        test_env = {key: value for key, value in os.environ.items() if not key.startswith("AWS_")}
        subprocess.run(
            ["cargo", "test", "--locked", "-p", "file-system-s3", "--test", "s3",
             "--", "--include-ignored"],
            env={**test_env, **config},
            check=True,
        )
        assert not client.list_objects_v2(Bucket=config["AWS_BUCKET"]).get("Contents")
        assert not client.list_multipart_uploads(Bucket=config["AWS_BUCKET"]).get("Uploads")
    finally:
        server.shutdown()
        thread.join()
        server.server_close()


if __name__ == "__main__":
    main()
