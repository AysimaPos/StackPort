export interface LogSource {
  id: string;
  label: string;
  labelKey: string;
  series: string | null;
  path: string;
  group: string;
  siteId: string | null;
}

export interface LogChunk {
  text: string;
  nextOffset: number;
  size: number;
  truncated: boolean;
}
