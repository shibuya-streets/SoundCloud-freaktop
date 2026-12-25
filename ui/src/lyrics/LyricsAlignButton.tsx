import { memo, useEffect, useState } from 'react';
import { rpc, useSlice } from '../core';
import type { LyricsEntry } from '../core/gen/rpc';
import { useT } from '../i18n';
import { openStar } from '../star';
import { LoaderIcon, SparklesIcon, StarIcon } from '../ui';
import './LyricsAlignButton.css';

const StarAlignButton = memo(function StarAlignButton({
  urn,
  entry,
  variant = 'bar',
}: {
  urn: string;
  entry: LyricsEntry;
  variant?: 'bar' | 'compact';
}) {
  const t = useT();
  const premium = useSlice('auth.session', (s) => s?.premium ?? false);

  if (
    entry.status !== 'plain' ||
    entry.own ||
    (entry.align_status !== 'available' && entry.align_status !== 'queued')
  ) {
    return null;
  }

  if (!premium) {
    return (
      <button
        type="button"
        data-ui="lyrics-align"
        data-variant={variant}
        onClick={() => openStar({ intent: 'buy' })}
        className={`ly-align-btn ly-align-btn--${variant} ly-align-btn--star`}
      >
        <SparklesIcon size={variant === 'compact' ? 12 : 13} />
        <span>{t('lySync')}</span>
        <span className="ly-align-btn__star">
          <StarIcon size={9} filled />
          <span>STAR</span>
        </span>
      </button>
    );
  }

  const queued = entry.align_requesting || entry.align_status === 'queued';

  return (
    <button
      type="button"
      data-ui="lyrics-align"
      data-variant={variant}
      disabled={queued}
      onClick={() => void rpc('lyrics.align', { urn }).catch(() => {})}
      className={`ly-align-btn ly-align-btn--${variant}`}
    >
      {queued ? (
        <LoaderIcon size={variant === 'compact' ? 12 : 13} className="ly-spin" />
      ) : (
        <SparklesIcon size={variant === 'compact' ? 12 : 13} />
      )}
      <span>{queued ? t('lySyncQueued') : t('lySync')}</span>
    </button>
  );
});

const autoTried = new Set<string>();

export const LyricsAlignButton = memo(function LyricsAlignButton(props: {
  urn: string;
  entry: LyricsEntry;
  variant?: 'bar' | 'compact';
}) {
  const [state, setState] = useState('local sync v5');
  const variant = props.variant ?? 'bar';
  const run = () => {
    setState('listening...');
    void rpc('ui.lyrics_local_sync', { urn: props.urn })
      .then(() => setState('local sync v5'))
      .catch((e) => setState(String(e?.message ?? e)));
  };
  const plain = props.entry.status === 'plain';
  useEffect(() => {
    if (!plain || localStorage.getItem('autoLocalSync') !== '1' || autoTried.has(props.urn)) return;
    autoTried.add(props.urn);
    void rpc('ui.lyrics_pc_busy')
      .then((busy) => (busy ? autoTried.delete(props.urn) : run()))
      .catch(() => {});
  }, [plain, props.urn]);
  return (
    <>
      <StarAlignButton {...props} />
      {props.entry.status === 'plain' && (
        <button
          type="button"
          className={`ly-align-btn ly-align-btn--${variant}`}
          disabled={state === 'listening...'}
          onClick={run}
        >
          {state}
        </button>
      )}
    </>
  );
});
