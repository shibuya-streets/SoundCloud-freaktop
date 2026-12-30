import { memo } from 'react';
import type { LyricLine } from '../core/gen/rpc';
import { PAUSE_MARKER, splitWordGroups } from './marks';

export const SyncedLineRow = memo(function SyncedLineRow({
  line,
  perChar,
  onPick,
}: {
  line: LyricLine;
  perChar: boolean;
  onPick: (time: number) => void;
}) {
  if (line.pause) {
    return (
      <div
        data-ui="lyrics-line"
        className="lyric-line lyric-pause"
        style={{ ['--pause-duration' as string]: `${line.duration ?? 2}s` }}
      >
        <span className="note-gradient-text">{PAUSE_MARKER}</span>
      </div>
    );
  }
  // (brackets) are backing vocals: drawn small under the line
  const found = Array.from(line.text.matchAll(/\(([^()]*)\)/g), (m) => m[1]).join(' ');
  const rest = line.text.replace(/\s*\([^()]*\)/g, '').trim();
  const main = rest || line.text;
  const back = rest ? found : '';
  let animatedIndex = 0;
  const draw = (text: string) =>
    !perChar
      ? text
      : splitWordGroups(text).map((group, gi) => {
          if (!group[0]?.animated) return <span key={gi}>{group.map((c) => c.ch).join('')}</span>;
          return (
            <span key={gi} className="lyric-word">
              {group.map((c, ci) => (
                <span key={ci} className="lyric-char" data-char-index={animatedIndex++}>
                  {c.ch}
                </span>
              ))}
            </span>
          );
        });
  return (
    <button type="button" data-ui="lyrics-line" className="lyric-line" onClick={() => onPick(line.time)}>
      <span className="lyric-fill">{draw(main)}</span>
      {back && (
        <span className="lyric-back">
          <span className="lyric-fill">{draw(back)}</span>
        </span>
      )}
    </button>
  );
});

export const PlainLyricsView = memo(function PlainLyricsView({
  text,
  variant = 'panel',
}: {
  text: string;
  variant?: 'panel' | 'compact';
}) {
  const fadeCls = variant === 'compact' ? 'ly-fade ly-fade--compact' : 'ly-fade ly-fade--panel';
  return (
    <div className={fadeCls}>
      <div className={variant === 'compact' ? 'ly-plain ly-plain--compact' : 'ly-plain'}>
        <div className="ly-plain__text">{text}</div>
      </div>
    </div>
  );
});
