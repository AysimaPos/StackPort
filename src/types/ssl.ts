export interface CertInfo {
  subject: string;
  notAfter: string;
  daysLeft: number;
  fingerprint: string;
  sans: string[];
}

export interface FirefoxPolicy {
  installed: boolean;
  enterpriseEnabled: boolean;
  caInstalled: boolean;
}

export interface SiteCert {
  siteId: string;
  domain: string;
  sans: string[];
  notAfter: string;
  daysLeft: number;
}

export interface SslView {
  ca: CertInfo | null;
  caPath: string;
  trusted: boolean;
  defaultCert: CertInfo | null;
  firefox: FirefoxPolicy;
  httpsPort: number;
  httpsActive: boolean;
  siteCerts: SiteCert[];
}
