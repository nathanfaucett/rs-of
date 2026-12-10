"""Native WebRTC negotiation probe. Never sends application data."""

import asyncio
import json
import sys

from aiortc import RTCConfiguration, RTCIceServer, RTCPeerConnection, RTCSessionDescription


async def main():
    fixture = json.loads(sys.stdin.readline())
    ice = fixture.get("ice")
    servers = [RTCIceServer(**ice)] if ice else []
    pc = RTCPeerConnection(RTCConfiguration(iceServers=servers))
    opened = asyncio.Event()

    @pc.on("datachannel")
    def on_channel(channel):
        assert channel.label == "signaling-probe" and channel.ordered
        channel.on("message", lambda _: sys.exit("unexpected application data"))
        opened.set()

    try:
        await pc.setRemoteDescription(RTCSessionDescription(sdp=fixture["offer"], type="offer"))
        await pc.setLocalDescription(await pc.createAnswer())
        answer = pc.localDescription.sdp
        if ice:
            lines = answer.splitlines()
            candidates = [line for line in lines if line.startswith("a=candidate:") and " typ relay" in line]
            assert candidates, "native Peer did not gather a TURN relay candidate"
            answer = "\r\n".join(line for line in lines if not line.startswith("a=candidate:") or line in candidates) + "\r\n"
        print(json.dumps(answer), flush=True)
        await opened.wait()
        print("open", flush=True)
        await asyncio.to_thread(sys.stdin.readline)
    finally:
        await pc.close()


asyncio.run(asyncio.wait_for(main(), 45))
