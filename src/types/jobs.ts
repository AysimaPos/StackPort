import type { IpcErrorPayload } from './errors';

export type JobStatus = 'queued' | 'running' | 'succeeded' | 'failed' | 'cancelled';

export interface JobUpdate {
  id: string;
  kind: string;
  title: string;
  status: JobStatus;
  progress: number | null;
  message: string | null;
  error: IpcErrorPayload | null;
  line: string | null;
}

export interface JobInfo extends Omit<JobUpdate, 'line'> {
  startedAt: string;
  finishedAt: string | null;
  log: string[];
}

export const isJobFinished = (status: JobStatus): boolean =>
  status === 'succeeded' || status === 'failed' || status === 'cancelled';
