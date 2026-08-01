import { useState, useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { listen } from '@tauri-apps/api/event';
import './App.css';

// Long enough to read a short result, short enough not to linger over the
// window the user is trying to type into.
const RESULT_LINGER_MS = 4000;
const HIDE_TRANSITION_MS = 400;

function App() {
  const [isRecording, setIsRecording] = useState(false);
  const [hasKey, setHasKey] = useState(true);
  const [keyDraft, setKeyDraft] = useState('');
  const [transcript, setTranscript] = useState('');
  const [showSettings, setShowSettings] = useState(false);
  const [isProcessing, setIsProcessing] = useState(false);
  const [isVisible, setIsVisible] = useState(true);
  const [audioLevel, setAudioLevel] = useState(0);
  const hideTimeoutRef = useRef<number | null>(null);

  useEffect(() => {
    invoke<boolean>('has_api_key')
      .then((present) => {
        setHasKey(present);
        if (!present) setShowSettings(true);
      })
      .catch(() => setHasKey(false));

    const setupListener = async () => {
      const unlistenVis = await listen<boolean>('visibility-change', async (event) => {
        const shouldShow = event.payload;
        if (!shouldShow) {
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
          // Rust already called window.show(). Now trigger CSS transition.
          setTimeout(() => setIsVisible(true), 20);
        }
      });

      const unlistenAudio = await listen<number>('audio-level', (event) => {
        // Boost visually. Event payload is RMS level (0.0 - 1.0, usually very small)
        setAudioLevel(Math.min(1, event.payload * 30));
      });

      return () => {
        unlistenVis();
        unlistenAudio();
      };
    };

    let unlistenAll: (() => void) | undefined;
    setupListener().then((f) => {
      unlistenAll = f;
    });
    return () => {
      if (unlistenAll) unlistenAll();
    };
  }, []);

  const saveKey = async () => {
    try {
      await invoke('set_api_key', { key: keyDraft });
      const present = await invoke<boolean>('has_api_key');
      setHasKey(present);
      setKeyDraft('');
      setShowSettings(false);
      setTranscript(present ? 'Key saved.' : 'Key was empty.');
    } catch (err) {
      setTranscript(`${err}`);
    }
  };

  const stopRecordingAndProcess = async () => {
    setIsProcessing(true);
    setAudioLevel(0);

    try {
      const savePath = await invoke<string>('stop_recording');
      setTranscript('Transcribing...');

      // Transcription, /grill and /cmd handling, and cleanup of the recording
      // all happen in Rust so the API key never reaches this process.
      const finalOutput = await invoke<string>('process_recording', { path: savePath });
      setTranscript(finalOutput);

      // Rust copies the text and, when auto-paste is available, hides this
      // window and pastes it. A notice comes back only when pasting was not
      // possible, in which case the result stays up so it can be pasted by hand.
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
      setShowSettings(true);
      return;
    }

    if (isRecording) {
      setIsRecording(false);
      await stopRecordingAndProcess();
    } else {
      try {
        await invoke('start_recording');
        setIsRecording(true);
        setTranscript('Listening...');
      } catch (err) {
        setTranscript(`${err}`);
      }
    }
  };

  return (
    <div className={`teleprompter-wrapper ${isVisible ? 'visible' : ''}`}>
      <div className={`teleprompter-container ${isRecording ? 'recording' : ''}`}>
        <div className="glow"></div>
        {/* Visualizer & Mic Icon */}
        <div className="mic-icon-wrapper" onClick={isProcessing ? undefined : toggleRecording}>
          <div
            className="visualizer-ring"
            style={{ transform: `scale(${1 + audioLevel * 0.5})`, opacity: isRecording ? 1 : 0 }}
          />
          <div className="mic-icon">
            {isProcessing ? (
              <svg className="spinner" viewBox="0 0 24 24" width="16" height="16">
                <circle cx="12" cy="12" r="10" fill="none" stroke="#fff" strokeWidth="4" strokeDasharray="30" />
              </svg>
            ) : (
              <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor">
                <path d="M12 14c1.66 0 3-1.34 3-3V5c0-1.66-1.34-3-3-3S9 3.34 9 5v6c0 1.66 1.34 3 3 3zm5-3c0 2.76-2.24 5-5 5s-5-2.24-5-5H5c0 3.53 2.61 6.43 6 6.92V21h2v-3.08c3.39-.49 6-3.39 6-6.92h-2z" />
              </svg>
            )}
          </div>
        </div>

        {/* Dynamic Text Area */}
        <div className="text-area">
          {showSettings ? (
            <input
              type="password"
              value={keyDraft}
              autoFocus
              onChange={(e) => setKeyDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') saveKey();
                if (e.key === 'Escape') setShowSettings(false);
              }}
              onBlur={saveKey}
              placeholder={hasKey ? 'Replace Groq API key...' : 'Paste Groq API key, press Enter'}
            />
          ) : (
            <span className="transcript-text">{transcript || 'Ready (Press Mic)'}</span>
          )}
        </div>

        {/* Action Controls */}
        <div className="actions">
          <button className="action-btn" title="Settings" onClick={() => setShowSettings(!showSettings)}>
            <svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              {showSettings ? <polyline points="20 6 9 17 4 12"></polyline> : <circle cx="12" cy="12" r="3"></circle>}
            </svg>
          </button>
        </div>
      </div>
    </div>
  );
}

export default App;
