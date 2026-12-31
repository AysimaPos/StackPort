export type ErrorKind =
  | 'notConfigured'
  | 'notInstalled'
  | 'alreadyInstalled'
  | 'alreadyRunning'
  | 'notRunning'
  | 'portInUse'
  | 'downloadFailed'
  | 'checksumMismatch'
  | 'extractFailed'
  | 'buildFailed'
  | 'configInvalid'
  | 'processFailed'
  | 'permissionDenied'
  | 'adminCancelled'
  | 'cancelled'
  | 'invalidInput'
  | 'notFound'
  | 'timeout'
  | 'conflict'
  | 'diskFull'
  | 'duplicateTld'
  | 'io'
  | 'internal';

export interface IpcErrorPayload {
  kind: ErrorKind;
  message: string;
  hint?: string;
  details?: string;
}
