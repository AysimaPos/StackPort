import type { ServiceStatus } from './services';

export type ResolverState =
  | { state: 'ok' }
  | { state: 'missing' }
  | { state: 'builtin' }
  | { state: 'foreign'; content: string }
  | { state: 'stale'; port: number };

export interface TldStatus {
  tld: string;
  resolver: ResolverState;
}

export interface DnsView {
  service: ServiceStatus;
  port: number;
  tlds: TldStatus[];
  resolverDir: string;
  resolverContent: string;
}

export interface DnsTestResult {
  host: string;
  serverAnswers: boolean;
  systemResolves: boolean;
}
