import { Icon } from '../Icon/Icon';
import { hueIcon, type ServiceHue } from './serviceHue';
import hues from './serviceHue.module.css';
import styles from './ServiceTile.module.css';

const GLYPH = { sm: 15, md: 17, lg: 21 } as const;

/** The coloured square that stands for a service. Decorative: its name is always written beside it. */
export function ServiceTile({ kind, size = 'md' }: { kind: ServiceHue; size?: keyof typeof GLYPH }) {
  return (
    <span className={`${styles.tile} ${hues[kind]} ${styles[size]}`} aria-hidden="true">
      <Icon name={hueIcon[kind]} size={GLYPH[size]} />
    </span>
  );
}
