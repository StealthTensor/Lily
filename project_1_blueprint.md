# Project 1: AI Screentime Tracker & Recursive Self-Improvement

## Overview
A comprehensive ecosystem (Desktop + Mobile + Browser) that tracks screentime and uses AI to enforce "Recursive Self-Improvement." The system analyzes weekly habits, suggests focus goals, auto-adjusts app blocking, and uses gamification (financial/point stakes) to ensure adherence.

## Core Features
1. **Omni-platform Tracking**: Native Desktop App (tracks active windows), Web Extension (granular URL tracking), and Mobile App (React Native/Expo).
2. **Recursive Self-Improvement**: AI reviews weekly data, identifies distraction trends, suggests new limits, and enforces them upon user approval.
3. **Gamification & Stakes**: Users earn points or lose money (donated/lost) when they break focus goals.

## Architecture

```mermaid
graph TD
    subgraph Clients
        A[Native Desktop App] --> |Syncs Usage| D[(Supabase Cloud DB)] 
        B[Web Extension] --> |Syncs Usage| D
        C[Mobile App - React Native] --> |Syncs Usage| D
// Minor tweak: fix edge case
// Minor tweak: refactor code block
    end

    subgraph Backend
        D --> E[AI Analysis Engine]
        E --> |Generates| F[Weekly Review & Goal Adjustments]
        F --> |Pushes Rules| A
        F --> |Pushes Rules| B
        F --> |Pushes Rules| C
    end

    subgraph Gamification
        F --> G{Goal Met?}
        G -->|Yes| H[Reward Points]
        G -->|No| I[Deduct Money/Stakes]
    end
```

## Tech Stack

- **Desktop**: Tauri (Rust + React) or Electron.
- **Mobile**: React Native / Expo (with native modules for screen tracking).
- **Extension**: Standard WebExtension API (React + Vite).
- **Backend/DB**: Supabase (PostgreSQL, Auth, Edge Functions).

## Monetization & Deployment
- **Model**: 100% Free / Open Source / Donation-based.
- **Deployment**: 
  - Desktop: GitHub Releases (Auto-updaters).
  - Mobile: App Store / Google Play.
  - DB: Supabase Cloud (Free Tier).
