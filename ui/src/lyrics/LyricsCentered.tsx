import type { ReactNode } from 'react';
import { useSlice } from '../core';
import { useVideoOpaque } from '../ui';
import { PlayerSeek } from '../player/PlayerSeek';
import { PlayerVolume } from '../player/PlayerTools';
import { SoundBtn } from '../sound/SoundBtn';
import { imageProxyUrl, SafeImg } from '../ui';
import { LyricsControls } from './LyricsControls';

export function LyricsCentered({ coverRaw, children }: { coverRaw: string | null; children: ReactNode }) {
  const track = useSlice('ui.player_track', (v) => v);
  const art = imageProxyUrl(coverRaw, 't500x500');
  // once the clip is on screen the cover gets out of the way
  const video = useVideoOpaque() === 'player-background';
  return (
    <div className="ly-center">
      {art && !video && <SafeImg src={art} alt="" draggable={false} className="ly-center__bg" />}
      <div className="ly-center__lyrics">{children}</div>
      {track?.urn && (
        <div className="ly-center__bar">
          <div className="ly-center__head">
            <div>
              <strong>{track.title}</strong>
              <small>{track.artist}</small>
            </div>
            <div className="ly-center__tools">
              <SoundBtn />
              <PlayerVolume />
            </div>
          </div>
          <div data-ui="progress">
            <PlayerSeek />
          </div>
          <LyricsControls urn={track.urn} isLocal={track.is_local} />
        </div>
      )}
    </div>
  );
}
