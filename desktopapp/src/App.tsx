import { useState, useEffect, useRef, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { listen } from '@tauri-apps/api/event';
import './App.css';

const RESULT_LINGER_MS = 4000;
const HIDE_TRANSITION_MS = 420;
// A focus warning stays up longer than a dictation result. It is meant to
// interrupt, so dismissing it should take a deliberate act.
const WARNING_LINGER_MS = 10000;
const STATS_WINDOW_HOURS = 24;
const TOP_APPS_SHOWN = 4;
// Bars in the recording visualiser. Each reacts to the level with its own
// offset so the row moves like a waveform rather than a single block.
const WAVE_BARS = 5;

type AppTotal = { app: string; seconds: number };
type FocusWarning = { app: string; used_minutes: number; limit_minutes: number; message: string };
type Panel = 'idle' | 'settings' | 'stats';

type FocusSettings = {
  enabled: boolean;
  distraction_apps: string[];
  daily_limit_minutes: number;
};

type Preferences = {
  language: string | null;
  enhance_model: string;
  tone_profile: string;
  auto_paste: boolean;
  focus: FocusSettings;
};

type Dictation = {
  text: string;
  needs_approval: boolean;
  question: string | null;
  seed: string | null;
};
type Turn = { question: string; answer: string };
type Grill = { seed: string; question: string; history: Turn[] };
type Review = { summary: string; suggested_limit_minutes: number };
type Score = { days_under: number; days_over: number; streak: number; points: number };

// Whisper auto-detects when no language is sent, which is the right default for
// anyone who mixes languages mid-sentence. Naming one improves accuracy when
// you know you will not.
const LANGUAGES: { code: string | null; label: string }[] = [
  { code: null, label: 'Auto' },
  { code: 'en', label: 'EN' },
  // Latin label rather than "తె": WebKitGTK falls back to a placeholder box
  // when no Telugu font is installed, which looks broken.
  { code: 'te', label: 'TE' },
];

function formatDuration(seconds: number): string {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.round((seconds % 3600) / 60);
  return hours > 0 ? `${hours}h ${minutes}m` : `${minutes}m`;
}

// Window resource classes are noisy: "org.mpris.YouTube.instance1",
// "vivaldi-bin". Show the most recognisable part instead.
function prettyAppName(resourceClass: string): string {
  const segment = resourceClass.split('.').pop() || resourceClass;
  const cleaned = segment.replace(/-bin$/, '').replace(/[-_]/g, ' ').trim();
  if (!cleaned) return resourceClass;
  return cleaned.charAt(0).toUpperCase() + cleaned.slice(1);
}

function App() {
  const [isRecording, setIsRecording] = useState(false);
  const [hasKey, setHasKey] = useState(true);
  const [keyDraft, setKeyDraft] = useState('');
  const [transcript, setTranscript] = useState('');
  const [panel, setPanel] = useState<Panel>('idle');
  const [isProcessing, setIsProcessing] = useState(false);
  const [isVisible, setIsVisible] = useState(true);
  const [audioLevel, setAudioLevel] = useState(0);
  const [warning, setWarning] = useState<FocusWarning | null>(null);
  const [totals, setTotals] = useState<AppTotal[] | null>(null);
  const [prefs, setPrefs] = useState<Preferences | null>(null);
  const [autostart, setAutostart] = useState(false);
  const [proposal, setProposal] = useState<string | null>(null);
  const [review, setReview] = useState<Review | 'loading' | null>(null);
  const [grill, setGrill] = useState<Grill | null>(null);
  const [score, setScore] = useState<Score | null>(null);

  const hideTimeoutRef = useRef<number | null>(null);
  const warningTimeoutRef = useRef<number | null>(null);

  useEffect(() => {
    invoke<boolean>('has_api_key')
      .then((present) => {
        setHasKey(present);
        if (!present) setPanel('settings');
      })
      .catch(() => setHasKey(false));

    invoke<Preferences>('get_preferences').then(setPrefs).catch(() => setPrefs(null));
    // Autostart lives in the XDG autostart directory rather than in
    // preferences, so it is read from the filesystem, not the prefs file.
    invoke<boolean>('get_autostart').then(setAutostart).catch(() => setAutostart(false));

    const setupListeners = async () => {
      const unlistenVis = await listen<boolean>('visibility-change', async (event) => {
        if (!event.payload) {
          setIsVisible(false);
          hideTimeoutRef.current = window.setTimeout(
            () => getCurrentWindow().setIgnoreCursorEvents(true),
            HIDE_TRANSITION_MS,
          );
        } else {
          if (hideTimeoutRef.current) {
            clearTimeout(hideTimeoutRef.current);
            hideTimeoutRef.current = null;
          }
          getCurrentWindow().setIgnoreCursorEvents(false);
          // Rust already called window.show(). Now trigger the CSS transition.
          setTimeout(() => setIsVisible(true), 20);
        }
      });

      const unlistenAudio = await listen<number>('audio-level', (event) => {
        // Payload is RMS, normally very small. Boost it for the visualiser.
        setAudioLevel(Math.min(1, event.payload * 30));
      });

      const unlistenFocus = await listen<FocusWarning>('focus-warning', (event) => {
        setWarning(event.payload);
        setPanel('idle');
        if (warningTimeoutRef.current) clearTimeout(warningTimeoutRef.current);
        warningTimeoutRef.current = window.setTimeout(() => {
          setWarning(null);
          getCurrentWindow().hide();
        }, WARNING_LINGER_MS);
      });

      return () => {
        unlistenVis();
        unlistenAudio();
        unlistenFocus();
      };
    };

    let cleanup: (() => void) | undefined;
    setupListeners().then((fn) => {
      cleanup = fn;
    });
    return () => {
      if (cleanup) cleanup();
      if (hideTimeoutRef.current) clearTimeout(hideTimeoutRef.current);
      if (warningTimeoutRef.current) clearTimeout(warningTimeoutRef.current);
    };
  }, []);

  const saveKey = useCallback(async () => {
    // An empty field means "left it alone", never "erase the stored key".
    // Submitting blank used to wipe a working key.
    if (!keyDraft.trim()) {
      setPanel('idle');
      return;
    }
    try {
      await invoke('set_api_key', { key: keyDraft });
      const present = await invoke<boolean>('has_api_key');
      setHasKey(present);
      setKeyDraft('');
      setPanel('idle');
      setTranscript('Key saved');
    } catch (err) {
      setTranscript(`${err}`);
    }
  }, [keyDraft]);

  // Writes straight through on every change. These are single-user local
  // settings, so there is nothing to reconcile and no reason to make the user
  // press Save.
  const updatePrefs = useCallback(
    (patch: Partial<Preferences>) => {
      if (!prefs) return;
      const next = { ...prefs, ...patch };
      setPrefs(next);
      invoke('set_preferences', { prefs: next }).catch((err) => setTranscript(`${err}`));
    },
    [prefs],
  );

  const updateFocus = useCallback(
    (patch: Partial<FocusSettings>) => {
      if (!prefs) return;
      updatePrefs({ focus: { ...prefs.focus, ...patch } });
    },
    [prefs, updatePrefs],
  );

  const approveProposal = useCallback(async () => {
    if (!proposal) return;
    const command = proposal;
    setProposal(null);
    setIsProcessing(true);
    setTranscript('Running');
    try {
      setTranscript(await invoke<string>('run_command', { command }));
    } catch (err) {
      setTranscript(`${err}`);
    }
    setIsProcessing(false);
  }, [proposal]);

  const runReview = useCallback(async () => {
    setReview('loading');
    try {
      setReview(await invoke<Review>('weekly_review'));
    } catch (err) {
      setReview(null);
      setTranscript(`${err}`);
    }
  }, []);

  const showStats = useCallback(async () => {
    if (panel === 'stats') {
      setPanel('idle');
      return;
    }
    setPanel('stats');
    setTotals(null);
    setReview(null);
    // Only meaningful once focus mode is on and has something to measure.
    invoke<Score>('focus_score').then(setScore).catch(() => setScore(null));
    try {
      const rows = await invoke<AppTotal[]>('usage_totals', { hours: STATS_WINDOW_HOURS });
      setTotals(rows);
    } catch (err) {
      setTotals([]);
      setTranscript(`${err}`);
    }
  }, [panel]);

  const stopRecordingAndProcess = async () => {
    setIsProcessing(true);
    setAudioLevel(0);

    try {
      const savePath = await invoke<string>('stop_recording');
      setTranscript('Transcribing');

      // Transcription, /grill, /cmd and /run handling, and cleanup of the
      // recording all happen in Rust so the API key never reaches this process.
      const result = await invoke<Dictation>('process_recording', { path: savePath });

      // A /run result is a proposed command, never something to paste. It is
      // shown for approval and goes no further on its own.
      if (result.needs_approval) {
        setProposal(result.text);
        setTranscript('');
        setIsProcessing(false);
        return;
      }

      // /grill answers with a question first. Speaking again answers it, and
      // the seed plus the exchanges so far are carried back each round.
      if (result.question) {
        setGrill((current) => ({
          seed: result.seed ?? current?.seed ?? '',
          question: result.question!,
          history: current?.history ?? [],
        }));
        setTranscript('');
        setIsProcessing(false);
        return;
      }
      // Mid-session, this dictation is the answer to the pending question. It
      // carries no prefix, so it comes back as plain text and is fed onward.
      let finalOutput = result.text;
      if (grill) {
        const history = [...grill.history, { question: grill.question, answer: result.text }];
        const next = await invoke<Dictation>('grill_answer', { seed: grill.seed, history });
        if (next.question) {
          setGrill({ seed: grill.seed, question: next.question, history });
          setTranscript('');
          setIsProcessing(false);
          return;
        }
        finalOutput = next.text;
      }
      setGrill(null);
      setTranscript(finalOutput);

      // Rust copies the text and, when auto-paste is available, hides this
      // window and pastes it. A notice comes back only when pasting was not
      // possible, in which case the result stays up to be pasted by hand.
      const notice = await invoke<string | null>('deliver_result', { text: finalOutput });
      if (notice) {
        setTranscript(`${finalOutput} — ${notice}`);
      } else {
        setTimeout(() => getCurrentWindow().hide(), RESULT_LINGER_MS);
      }
    } catch (err) {
      setTranscript(`${err}`);
    }
    setIsProcessing(false);
  };

  const toggleRecording = async () => {
    if (!hasKey) {
      setPanel('settings');
      return;
    }
    if (isRecording) {
      setIsRecording(false);
      await stopRecordingAndProcess();
      return;
    }
    try {
      await invoke('start_recording');
      setIsRecording(true);
      setWarning(null);
      setPanel('idle');
      setTranscript('Listening');
    } catch (err) {
      setTranscript(`${err}`);
    }
  };

  const status = isRecording
    ? 'recording'
    : isProcessing
      ? 'processing'
      : warning
        ? 'alert'
        : 'idle';

  return (
    <div className={`stage ${isVisible ? 'is-visible' : ''}`}>
      <div className={`pill pill--${status} ${panel !== 'idle' ? 'pill--expanded' : ''}`}>
        <div className="pill__sheen" aria-hidden="true" />

        <button
          className="orb"
          onClick={isProcessing ? undefined : toggleRecording}
          aria-label={isRecording ? 'Stop recording' : 'Start recording'}
          disabled={isProcessing}
        >
          {isProcessing ? (
            <span className="orb__spinner" aria-hidden="true" />
          ) : isRecording ? (
            <span className="wave" aria-hidden="true">
              {Array.from({ length: WAVE_BARS }, (_, i) => (
                <i
                  key={i}
                  style={{
                    // Centre bars react most, edges least, so the row reads as
                    // a waveform instead of a flat block.
                    transform: `scaleY(${
                      0.25 + audioLevel * (1 - Math.abs(i - (WAVE_BARS - 1) / 2) / WAVE_BARS)
                    })`,
                  }}
                />
              ))}
            </span>
          ) : (
            <svg viewBox="0 0 24 24" width="15" height="15" fill="currentColor" aria-hidden="true">
              <path d="M12 14c1.66 0 3-1.34 3-3V5c0-1.66-1.34-3-3-3S9 3.34 9 5v6c0 1.66 1.34 3 3 3zm5-3c0 2.76-2.24 5-5 5s-5-2.24-5-5H5c0 3.53 2.61 6.43 6 6.92V21h2v-3.08c3.39-.49 6-3.39 6-6.92h-2z" />
            </svg>
          )}
        </button>

        <div className="body">
          {panel === 'settings' ? (
            <div className="panel">
              <label className="row">
                <span className="row__label">Groq key</span>
                <input
                  className="field"
                  type="password"
                  value={keyDraft}
                  autoFocus
                  onChange={(e) => setKeyDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') saveKey();
                    if (e.key === 'Escape') setPanel('idle');
                  }}
                  // Also commits on blur. Enter-only meant typing a key and
                  // clicking away lost it silently. Blank input is ignored, so
                  // this cannot wipe a stored key.
                  onBlur={saveKey}
                  placeholder={hasKey ? 'Stored — type to replace' : 'Paste key, press Enter'}
                />
              </label>

              <div className="row">
                <span className="row__label">Speech</span>
                <div className="seg">
                  {LANGUAGES.map((lang) => (
                    <button
                      key={lang.label}
                      className={prefs?.language === lang.code ? 'is-on' : ''}
                      onClick={() => updatePrefs({ language: lang.code })}
                    >
                      {lang.label}
                    </button>
                  ))}
                </div>
                <button
                  className={`switch ${prefs?.auto_paste ? 'is-on' : ''}`}
                  role="switch"
                  aria-checked={!!prefs?.auto_paste}
                  onClick={() => updatePrefs({ auto_paste: !prefs?.auto_paste })}
                >
                  <span />
                </button>
                <span className="row__hint">paste</span>
              </div>

              <div className="row">
                <span className="row__label">Focus</span>
                <button
                  className={`switch ${prefs?.focus.enabled ? 'is-on' : ''}`}
                  role="switch"
                  aria-checked={!!prefs?.focus.enabled}
                  onClick={() => updateFocus({ enabled: !prefs?.focus.enabled })}
                >
                  <span />
                </button>
                <input
                  className="field field--num"
                  type="number"
                  min={0}
                  value={prefs?.focus.daily_limit_minutes ?? 60}
                  onChange={(e) =>
                    updateFocus({ daily_limit_minutes: Math.max(0, Number(e.target.value) || 0) })
                  }
                />
                <span className="row__hint">min/day</span>
              </div>

              <label className="row">
                <span className="row__label">Your voice</span>
                <input
                  className="field"
                  type="text"
                  defaultValue={prefs?.tone_profile ?? ''}
                  placeholder="terse, no adverbs, British spelling"
                  onBlur={(e) => updatePrefs({ tone_profile: e.target.value })}
                />
              </label>

              <div className="row">
                <span className="row__label">At login</span>
                <button
                  className={`switch ${autostart ? 'is-on' : ''}`}
                  role="switch"
                  aria-checked={autostart}
                  onClick={async () => {
                    const next = !autostart;
                    try {
                      await invoke('set_autostart', { enabled: next });
                      // Read back rather than assuming, so a failed write does
                      // not leave the toggle claiming something untrue.
                      setAutostart(await invoke<boolean>('get_autostart'));
                    } catch (err) {
                      setTranscript(`${err}`);
                    }
                  }}
                >
                  <span />
                </button>
                <span className="row__hint">track in background</span>
              </div>

              <label className="row">
                <span className="row__label">Distractions</span>
                <input
                  className="field"
                  type="text"
                  defaultValue={prefs?.focus.distraction_apps.join(', ') ?? ''}
                  placeholder="youtube, reddit, steam"
                  // Committed on blur rather than per keystroke, so typing a
                  // comma does not momentarily create an empty pattern.
                  onBlur={(e) =>
                    updateFocus({
                      distraction_apps: e.target.value
                        .split(',')
                        .map((s) => s.trim())
                        .filter(Boolean),
                    })
                  }
                />
              </label>
            </div>
          ) : panel === 'stats' && review ? (
            <div className="stats">
              {review === 'loading' ? (
                <span className="muted">
                  Reviewing your week<span className="ellipsis" aria-hidden="true" />
                </span>
              ) : (
                <>
                  <span className="review__text">{review.summary}</span>
                  <div className="review__action">
                    <span className="muted">
                      Suggests {review.suggested_limit_minutes} min/day
                    </span>
                    <button
                      className="confirm"
                      onClick={() => {
                        updateFocus({ daily_limit_minutes: review.suggested_limit_minutes });
                        setReview(null);
                        setTranscript(`Limit set to ${review.suggested_limit_minutes} min`);
                      }}
                    >
                      Apply
                    </button>
                  </div>
                </>
              )}
            </div>
          ) : panel === 'stats' ? (
            <div className="stats">
              {totals === null ? (
                <span className="muted">Reading usage…</span>
              ) : totals.length === 0 ? (
                <span className="muted">Nothing tracked yet today</span>
              ) : (
                <>
                {prefs?.focus.enabled && score && (
                  <div className="scoreline">
                    <span>
                      {score.streak > 0
                        ? `${score.streak}-day streak`
                        : 'Streak broken today'}
                    </span>
                    <span className="muted">
                      {score.points} pts · {score.days_over} over in 7 days
                    </span>
                  </div>
                )}
                {totals.slice(0, TOP_APPS_SHOWN).map((row, i) => {
                  const longest = totals[0].seconds || 1;
                  return (
                    <div
                      className="stat"
                      key={row.app}
                      style={{ animationDelay: `${i * 45}ms` }}
                    >
                      <span className="stat__name">{prettyAppName(row.app)}</span>
                      <span className="stat__track">
                        <span
                          className="stat__fill"
                          style={{ width: `${Math.max(4, (row.seconds / longest) * 100)}%` }}
                        />
                      </span>
                      <span className="stat__value">{formatDuration(row.seconds)}</span>
                    </div>
                  );
                })}
                </>
              )}
            </div>
          ) : grill ? (
            <div className="proposal">
              <span className="proposal__label">
                Grilling · {grill.history.length + 1} of 4
              </span>
              <span className="review__text">{grill.question}</span>
            </div>
          ) : proposal ? (
            <div className="proposal">
              <span className="proposal__label">Run this?</span>
              <code className="proposal__cmd">{proposal}</code>
            </div>
          ) : warning ? (
            <div className="warning">
              <span className="warning__app">{prettyAppName(warning.app)}</span>
              <span className="warning__text">{warning.message}</span>
            </div>
          ) : (
            <span className={`line ${status === 'idle' && !transcript ? 'muted' : ''}`} key={transcript}>
              {transcript || 'Ready'}
              {(isRecording || isProcessing) && <span className="ellipsis" aria-hidden="true" />}
            </span>
          )}
        </div>

        <div className="controls">
          {panel === 'stats' && !review && (
            <button className="ghost" title="Review my week" aria-label="Review my week" onClick={runReview}>
              <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <path d="M12 2a10 10 0 1 0 10 10" />
                <path d="M12 7v5l3 2" />
              </svg>
            </button>
          )}
          {proposal && (
            <>
              <button className="confirm" onClick={approveProposal} title="Run">
                Run
              </button>
              <button className="ghost" onClick={() => setProposal(null)} title="Cancel">
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
                  <path d="M18 6 6 18M6 6l12 12" />
                </svg>
              </button>
            </>
          )}
          <button
            className={`ghost ${panel === 'stats' ? 'is-on' : ''}`}
            title="Screentime today"
            aria-label="Screentime today"
            onClick={showStats}
          >
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
              <path d="M4 19V10M10 19V5M16 19v-6M22 19H2" />
            </svg>
          </button>
          <button
            className={`ghost ${panel === 'settings' ? 'is-on' : ''}`}
            title="API key"
            aria-label="API key"
            onClick={() => setPanel(panel === 'settings' ? 'idle' : 'settings')}
          >
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              {panel === 'settings' ? (
                <polyline points="20 6 9 17 4 12" />
              ) : (
                <>
                  <circle cx="12" cy="12" r="3" />
                  <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.6h.09A1.65 1.65 0 0 0 10.6 3.09V3a2 2 0 0 1 4 0v.09A1.65 1.65 0 0 0 16 4.6a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 20.4 9v.09a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
                </>
              )}
            </svg>
          </button>
        </div>

        <div className="underglow" aria-hidden="true" />
      </div>
    </div>
  );
}

export default App;
