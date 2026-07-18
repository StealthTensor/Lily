import { useState, useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { writeText } from '@tauri-apps/plugin-clipboard-manager';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { listen } from '@tauri-apps/api/event';
import './App.css';

function App() {
  const [isRecording, setIsRecording] = useState(false);
  const [apiKey, setApiKey] = useState('');
  const [transcript, setTranscript] = useState('');
  const [showSettings, setShowSettings] = useState(false);
  const [isProcessing, setIsProcessing] = useState(false);
  const [isVisible, setIsVisible] = useState(true);
  const [audioLevel, setAudioLevel] = useState(0);
  const hideTimeoutRef = useRef<number | null>(null);

  useEffect(() => {
    const storedKey = localStorage.getItem('groq_api_key');
    if (storedKey) setApiKey(storedKey);

    const setupListener = async () => {
      const unlistenVis = await listen<boolean>('visibility-change', async (event) => {
        const shouldShow = event.payload;
        if (!shouldShow) {
          setIsVisible(false);
          hideTimeoutRef.current = window.setTimeout(() => getCurrentWindow().setIgnoreCursorEvents(true), 400); // Wait for CSS transition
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
    setupListener().then(f => { unlistenAll = f; });
    return () => { if (unlistenAll) unlistenAll(); };
  }, []);

  const handleEnhanceWithLLM = async (text: string) => {
    if (!text.trim()) return text;
    
    // Check for Command Mode / Grill Mode trigger
    const isGrillMode = text.toLowerCase().startsWith('/grill');
    const isCommandMode = text.toLowerCase().startsWith('/cmd');
    
    if (!isGrillMode && !isCommandMode) return text; // Raw paste if no command
    
    const prompt = isGrillMode 
      ? `You are an adversarial editor. The user dictated the following raw thought. Expand on it, challenge its assumptions, make it rigorous, and output ONLY the final polished text without any conversational filler:\n\n${text.replace(/^\/grill/i, '')}`
      : `You are an expert editor. Execute the following voice command on the dictated text. Output ONLY the resulting text.\n\nCommand & Text: ${text.replace(/^\/cmd/i, '')}`;

    try {
      const response = await fetch('https://api.groq.com/openai/v1/chat/completions', {
        method: 'POST',
        headers: {
          'Authorization': `Bearer ${apiKey}`,
          'Content-Type': 'application/json',
        },
        body: JSON.stringify({
          model: 'llama3-8b-8192',
          messages: [{ role: 'user', content: prompt }],
          temperature: 0.3
        })
      });

      const data = await response.json();
      if (data.choices && data.choices.length > 0) {
        return data.choices[0].message.content.trim();
      }
    } catch (e: any) {
      console.error('LLM Enhancement failed:', e);
      return text + ` [LLM failed: ${e.message}]`;
    }
    return text;
  };

  const stopRecordingAndProcess = async () => {
    setIsProcessing(true);
    setAudioLevel(0);
    
    try {
      const savePath = await invoke<string>('stop_recording');
      setTranscript("Transcribing...");
      
      const fileData = await invoke<Uint8Array>('read_audio_file', { path: savePath });
      const audioBlob = new Blob([fileData], { type: 'audio/wav' });
      
      const formData = new FormData();
      formData.append('file', audioBlob, 'audio.wav');
      formData.append('model', 'whisper-large-v3');
      
      const response = await fetch('https://api.groq.com/openai/v1/audio/transcriptions', {
        method: 'POST',
        headers: {
          'Authorization': `Bearer ${apiKey}`
        },
        body: formData
      });
      
      const result = await response.json();
      
      if (!response.ok) {
        throw new Error(result.error?.message || `HTTP ${response.status}`);
      }
      
      let finalOutput = result.text || '';
      
      if (finalOutput) {
        setTranscript("Enhancing...");
        finalOutput = await handleEnhanceWithLLM(finalOutput);
        setTranscript(finalOutput);
        
        // Copy to clipboard for easy pasting anywhere
        await writeText(finalOutput);
      } else {
        setTranscript("Could not transcribe (audio was empty).");
      }
    } catch (err: any) {
      console.error('Transcription error:', err);
      setTranscript(`API Error: ${err.message || err.toString()}`);
    }
    setIsProcessing(false);
  };

  const toggleRecording = async () => {
    if (!apiKey) {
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
        setTranscript("Listening...");
      } catch (err: any) {
        console.error("Error accessing mic:", err);
        setTranscript(`Mic Error: ${err.message || err.toString()}`);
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
              value={apiKey}
              onChange={(e) => {
                setApiKey(e.target.value);
                localStorage.setItem('groq_api_key', e.target.value);
              }}
              placeholder="Groq API Key..."
            />
          ) : (
            <span className="transcript-text">{transcript || "Ready (Press Mic)"}</span>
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
