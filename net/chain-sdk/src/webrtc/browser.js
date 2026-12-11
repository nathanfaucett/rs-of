// The Rust adapter owns one instance and closes it when admission or history exchange ends.
export class BrowserChannel {
  constructor(ice, fragmentLimit, queueLimit) {
    this.pc = new RTCPeerConnection(ice);
    this.dc = this.pc.createDataChannel('of-chain', { ordered: true, negotiated: true, id: 0 });
    this.dc.binaryType = 'arraybuffer';
    this.dc.bufferedAmountLowThreshold = fragmentLimit * 4;
    this.queue = [];
    this.dc.onmessage = ({ data }) => {
      if (this.closed) return;
      if (!(data instanceof ArrayBuffer) || data.byteLength > fragmentLimit || this.queue.length >= queueLimit) {
        this.close();
        return;
      }
      this.queue.push(new Uint8Array(data));
      this.wakeRead?.();
    };
    this.dc.onclose = () => this.close(true);
    // Chromium can report SCTP shutdown as an error before the close event.
    this.dc.onerror = () => this.close(true);
    this.pc.onconnectionstatechange = () => {
      if (['failed', 'closed'].includes(this.pc.connectionState)) this.close(true);
    };
  }

  async gather(offer) {
    if (offer !== undefined) await this.pc.setRemoteDescription({ type: 'offer', sdp: offer });
    await this.pc.setLocalDescription(offer === undefined ? await this.pc.createOffer() : await this.pc.createAnswer());
    await this.wait(this.pc, 'icegatheringstatechange', () => this.pc.iceGatheringState === 'complete');
    return this.localDescription();
  }

  async connect(answer) {
    if (answer !== undefined) await this.pc.setRemoteDescription({ type: 'answer', sdp: answer });
    await this.wait(this.dc, 'open', () => this.dc.readyState === 'open');
  }

  localDescription() { return this.pc.currentLocalDescription?.sdp ?? this.pc.localDescription?.sdp; }
  remoteDescription() { return this.pc.currentRemoteDescription?.sdp; }

  wait(target, event, ready) {
    return new Promise((resolve, reject) => {
      const check = () => {
        if (!this.closed && !ready()) return;
        target.removeEventListener(event, check);
        this.wakeWrite = undefined;
        if (this.closed) reject(new Error('DataChannel closed'));
        else resolve();
      };
      this.wakeWrite = check;
      target.addEventListener(event, check);
      check();
    });
  }

  async send(data) {
    await this.wait(this.dc, 'bufferedamountlow', () => this.dc.bufferedAmount <= this.dc.bufferedAmountLowThreshold);
    this.dc.send(data);
  }

  async receive() {
    if (this.wakeRead) throw new Error('DataChannel receive already pending');
    if (!this.closed && !this.queue.length) {
      await new Promise(resolve => { this.wakeRead = resolve; });
      this.wakeRead = undefined;
    }
    if (this.closed && !this.queue.length) {
      if (this.eof) return null;
      throw new Error('DataChannel closed');
    }
    return this.queue.shift();
  }

  close(eof = false) {
    if (this.closed) return;
    this.closed = true;
    this.eof = eof;
    if (!eof) this.queue.length = 0;
    this.wakeRead?.();
    this.wakeWrite?.();
    this.dc.close();
    this.pc.close();
  }
}
