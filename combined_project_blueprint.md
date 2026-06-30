# Unified Omni-Assistant: Screentime Tracker & Voice Teleprompter

## Overview
A unified AI companion that serves as both a proactive productivity enforcer and a reactive voice-driven assistant. It tracks your cross-platform screentime, manages focus goals with stakes, and provides an Apple-level clean teleprompter UI on Linux (Wayland) for voice dictation, prompt enhancement, and system commands.

## Core Interaction Model
- **Unified Companion**: The voice assistant *is* the screentime tracker. 
- **Reactive (Voice Mode)**: Triggered via global shortcut. Summons the top-center floating teleprompter UI. You speak (Telugu/English), it uses context-awareness (vision) to understand your screen, enhances your prompt (or asks `/grill` questions), and auto-pastes the result or executes a command. 
- **Proactive (Focus Mode)**: Runs in background tracking usage. If you break a focus goal (e.g., watching YouTube during work), the teleprompter UI pops up aggressively accompanied by a verbal audio warning ("Focus!").
- **Weekly Review (Text Chat)**: At the end of the week, the AI initiates a text chat interface to review your stats, adjust app limits, and manage gamification stakes (points/money).

## Mobile Companion
- **React Native App**: Tracks mobile screentime and syncs to the central database.
- **Voice AI on the go**: Acts as your voice assistant when away from the desktop, maintaining context of your goals and usage.

## Architecture


```mermaid
graph TD
    subgraph Desktop Client [Tauri / Electron - Wayland]
        A[Global Shortcut / Background Tracker] --> B[Floating Teleprompter UI]
        B --> C[Audio/Screen Capture]
        A --> D[App/URL Screentime Data]
        D --> |Distraction Detected| B
    end

    subgraph Mobile Client [React Native]
        E[Mobile Tracker] --> F[Mobile Voice UI]
    end

    subgraph Backend & AI APIs
        C --> G[Groq: Fast Whisper + Vision LLM]
        F --> G
        D --> H[(Supabase: Auth, DB, Sync)]
        E --> H
        H --> I[AI Weekly Review Engine]
        I --> |Text Chat via UI| B
    end

    G --> J[Auto-Paste / Execute Command]
```

## Tech Stack
- **Desktop**: Tauri (React/Vite) or Electron. (Linux/Wayland Native UI).
- **Mobile**: React Native / Expo.
- **Backend**: Supabase (Free Tier / Self-hosted).
- **AI**: Groq API (Whisper + Llama-3/GPT-4o). 

## Monetization & Deployment
- **Model**: 100% Free / Open Source. Bring Your Own Key (BYOK) for Groq/OpenAI.
- **Deployment**: GitHub Releases (Desktop), App Stores (Mobile).
