export interface RFBCredentials { username?: string; password?: string; target?: string }

export interface RFBOptions {
  /** Whether others may stay connected. Default true. */
  shared?: boolean;
  credentials?: RFBCredentials;
  wsProtocols?: string | string[];
}

/** What a server must be reached through: a WebSocket, an RTCDataChannel, or an object of your own that behaves like one. */
export interface RFBChannel {
  binaryType: string;
  readonly readyState: number | string;
  onmessage: ((event: any) => void) | null;
  onclose: ((event: any) => void) | null;
  onerror: ((event: any) => void) | null;
  send(data: Uint8Array<ArrayBuffer>): void;
  close(): void;
}

export interface RFBEventMap {
  connect: CustomEvent<Record<string, never>>;
  disconnect: CustomEvent<{ clean: boolean }>;
  credentialsrequired: CustomEvent<{ types: string[] }>;
  securityfailure: CustomEvent<{ status: number; reason?: string }>;
  clipboard: CustomEvent<{ text: string }>;
  bell: CustomEvent<Record<string, never>>;
  desktopname: CustomEvent<{ name: string }>;
  capabilities: CustomEvent<{ capabilities: { power: boolean } }>;
  clippingviewport: CustomEvent<boolean>;
}

/** A VNC connection, drawn in an element. The interface is the one that noVNC documents. */
export default class RFB extends EventTarget {
  /** Where the compiled core is. Set it before the first connection if you move the file. */
  static wasm: URL | string;
  /** The script that decodes JPEG pictures beside the page. Null to do without. */
  static jpegWorker: URL | string | null;

  constructor(target: Element, urlOrChannel: string | URL | RFBChannel, options?: RFBOptions);

  viewOnly: boolean;
  focusOnClick: boolean;
  dragViewport: boolean;
  background: string;
  clipViewport: boolean;
  scaleViewport: boolean;
  resizeSession: boolean;
  /** 0 to 9. */
  qualityLevel: number;
  /** 0 to 9. */
  compressionLevel: number;
  readonly capabilities: { power: boolean };
  readonly clippingViewport: boolean;

  approveServer(): void;
  blur(): void;
  focus(options?: FocusOptions): void;
  disconnect(): void;
  machineShutdown(): void;
  machineReboot(): void;
  machineReset(): void;
  clipboardPasteFrom(text: string): void;
  sendCredentials(credentials: RFBCredentials): void;
  sendKey(keysym: number, code: string | null, down?: boolean): void;
  sendCtrlAltDel(): void;
  getImageData(): ImageData;
  toBlob(callback: BlobCallback, type?: string, quality?: number): void;
  toDataURL(type?: string, quality?: number): string;

  addEventListener<K extends keyof RFBEventMap>(type: K, listener: (event: RFBEventMap[K]) => void, options?: boolean | AddEventListenerOptions): void;
  addEventListener(type: string, listener: EventListenerOrEventListenerObject | null, options?: boolean | AddEventListenerOptions): void;
  removeEventListener<K extends keyof RFBEventMap>(type: K, listener: (event: RFBEventMap[K]) => void, options?: boolean | EventListenerOptions): void;
  removeEventListener(type: string, listener: EventListenerOrEventListenerObject | null, options?: boolean | EventListenerOptions): void;
}
