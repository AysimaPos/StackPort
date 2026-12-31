import { t, type MessageKey } from '../../i18n';
import type { ConsequenceKind } from '../../types';

/** One sentence per `ConsequenceKind`, spelled once so the confirm modal, the applied list and
 *  the pending panel can never drift apart. */
const KEYS: Record<ConsequenceKind, MessageKey> = {
  nginxRerender: 'settings.consequenceNginxRerender',
  certificateReissue: 'settings.consequenceCertificateReissue',
  mysqlCnfPort: 'settings.consequenceMysqlCnfPort',
  mysqlRestartNeeded: 'settings.consequenceMysqlRestartNeeded',
  dnsRestart: 'settings.consequenceDnsRestart',
  resolverRewrite: 'settings.consequenceResolverRewrite',
  phpShimRerender: 'settings.consequencePhpShimRerender',
};

export const consequenceLabel = (kind: ConsequenceKind): string => t(KEYS[kind]);
