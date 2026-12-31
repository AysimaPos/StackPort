import { t } from '../../i18n';
import { useConfirm } from '../../stores/confirm';
import { Button } from '../Button/Button';
import { Modal } from '../Modal/Modal';
import styles from './ConfirmHost.module.css';

/** Shows the question `askUser` is waiting on. Closing it in any way means no. */
export function ConfirmHost() {
  const question = useConfirm((s) => s.question);
  const { answer } = useConfirm.getState();
  if (!question) return null;
  return (
    <Modal
      open
      title={question.title}
      onClose={() => answer(false)}
      actions={
        <>
          <Button onClick={() => answer(false)}>{t('common.cancel')}</Button>
          <Button variant={question.danger ? 'danger' : 'primary'} onClick={() => answer(true)}>
            {question.action}
          </Button>
        </>
      }
    >
      {question.body ? <p className={styles.body}>{question.body}</p> : null}
    </Modal>
  );
}
