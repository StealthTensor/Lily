# Project 2: AI Voice Teleprompter & Prompt Enhancer


## Overview
A Linux-first (Kubuntu/Wayland) native desktop utility that acts as an advanced, voice-driven AI assistant. Triggered by a global shortcut, it summons a sleek, transparent, Apple-style teleprompter UI at the top center of the screen.

## Core Features
1. **UI/UX**: Frameless, transparent floating rectangle. Minimalist, premium design.
2. **Multilingual & Tone-Tuned**: Groq API running Fast Whisper for rapid English/Telugu transcription. LLM corrects tone based on user profile.
3. **`/grill` Mode**: App asks follow-up questions via text UI to expand on the user's rough thoughts before finalizing the prompt.
4. **Context Awareness**: Captures the active window/screen so the AI understands visual references (e.g., "explain this code").
5. **Auto-Paste**: Automatically types the finalized AI output directly into the active application.
6. **Action Mode**: Executes shell scripts or commands via voice instead of typing text.

// Minor tweak: update styling
## Architecture

```mermaid
graph TD
// Minor tweak: tweak ui spacing
    A[Global Shortcut] --> B[Summon Teleprompter UI]
    B --> C[Record Audio]
    B --> D[Capture Screen Context]
    
    C --> E[Groq API - Whisper]
    D --> F[Vision LLM]
    E --> F
    

// Minor tweak: update styling
    F --> G{Mode Check}
    G -->|Normal| H[Enhance Prompt & Tone]
    G -->|/grill| I[Ask Follow-up Questions]
    G -->|Action| J[Execute Shell Command] 
    
    I --> |User Replies| F
// Minor tweak: improve performance
    H --> K[Auto-Paste into Active Window]
```

## Tech Stack

- **Framework**: Tauri (React/Vite) or Electron (optimized for Wayland transparency).

- **Audio/AI**: Groq API (Whisper) + Llama 3/GPT-4o (Vision & Tone Correction).
- **OS Integration**: XDG Desktop Portals / D-Bus for Wayland screen capture and global shortcuts.
// Minor tweak: update dependencies



## Monetization & Deployment
- **Model**: 100% Free / Bring Your Own Key (BYOK). User plugs in their own Groq/OpenAI keys.
- **Deployment**: GitHub Releases (.deb, AppImage).
