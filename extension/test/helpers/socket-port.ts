// A PortLike over the app's Unix socket (or a child process' stdio), with the
// Native Messaging framing: 4-byte length in native byte order + UTF-8 JSON.
import net from 'node:net';
import os from 'node:os';
import type { ChildProcess } from 'node:child_process';
import type { Readable, Writable } from 'node:stream';
import type { PortLike } from '../../src/lib/client.ts';

const LE = os.endianness() === 'LE';

export function encodeFrame(msg: unknown): Buffer {
  const body = Buffer.from(JSON.stringify(msg), 'utf8');
  const head = Buffer.alloc(4);
  if (LE) head.writeUInt32LE(body.length);
  else head.writeUInt32BE(body.length);
  return Buffer.concat([head, body]);
}

/** Splits a byte stream into frames. */
export function frameReader(onFrame: (msg: any) => void): (chunk: Buffer) => void {
  let buf = Buffer.alloc(0);
  return (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    while (buf.length >= 4) {
      const len = LE ? buf.readUInt32LE(0) : buf.readUInt32BE(0);
      if (buf.length < 4 + len) break;
      const body = buf.subarray(4, 4 + len);
      buf = buf.subarray(4 + len);
      onFrame(JSON.parse(body.toString('utf8')));
    }
  };
}

function streamPort(input: Readable, output: Writable, close: () => void): PortLike {
  const msgListeners: Array<(m: any) => void> = [];
  const discListeners: Array<(r?: string) => void> = [];
  let closed = false;
  const fireDisconnect = (reason?: string) => {
    if (closed) return;
    closed = true;
    for (const l of discListeners) l(reason);
  };
  input.on('data', frameReader((m) => msgListeners.forEach((l) => l(m))));
  input.on('end', () => fireDisconnect('Native host has exited.'));
  input.on('error', (e) => fireDisconnect(String(e)));
  return {
    postMessage(msg) {
      if (closed) throw new Error('Attempting to use a disconnected port object');
      output.write(encodeFrame(msg));
    },
    disconnect() {
      closed = true; // like chrome: no onDisconnect for the side that disconnects
      close();
    },
    onMessage: { addListener: (cb) => void msgListeners.push(cb) },
    onDisconnect: { addListener: (cb) => void discListeners.push(cb) },
  };
}

/** Connects straight to the app socket (skipping sandiq-native-host). */
export function unixSocketPort(path: string): PortLike {
  const sock = net.createConnection(path);
  return streamPort(sock, sock, () => sock.destroy());
}

/** Talks through a spawned sandiq-native-host, exactly like the browser does. */
export function childProcessPort(child: ChildProcess): PortLike {
  return streamPort(child.stdout!, child.stdin!, () => child.kill());
}
