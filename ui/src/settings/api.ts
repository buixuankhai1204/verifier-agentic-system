import { invoke } from '@tauri-apps/api/core';

export type TokenKind = 'aiKey' | 'githubToken';

export type ProviderId = 'anthropic' | 'openai' | 'gemini';

export interface AiProvider {
  id: ProviderId;
  name: string;
  defaultModel: string;
  suggestedModels: string[];
  keySaved: boolean;
}

export interface SavedTokens {
  aiKey: boolean;
  aiKeys?: Record<ProviderId, boolean>;
  githubToken: boolean;
}

export interface Preferences {
  provider?: ProviderId;
  model: string;
  tokenBudget: number;
  dailyReviewLimit: number;
  scanIntervalMinutes?: number;
  autoScan?: boolean;
  smartRouting?: boolean;
  modelLow?: string;
  modelHigh?: string;
}

export interface Repository {
  id: string;
  owner: string;
  name: string;
  branchPattern: string;
  autoPost: boolean;
}

export interface Page<T> {
  items: T[];
  total: number;
  page: number;
  perPage: number;
}

export const savedTokens = () => invoke<SavedTokens>('saved_tokens');

export const aiProviders = () => invoke<AiProvider[]>('ai_providers');

export const saveToken = (kind: TokenKind, token: string, provider?: ProviderId) =>
  invoke<void>('save_token', { kind, token, provider });

export const deleteToken = (kind: TokenKind, provider?: ProviderId) =>
  invoke<void>('delete_token', { kind, provider });

export const preferences = () => invoke<Preferences>('preferences');

export const savePreferences = (changed: Preferences) =>
  invoke<Preferences>('save_preferences', { ...changed });

export const listRepositories = (page: number) =>
  invoke<Page<Repository>>('list_repositories', { page });

export const addRepository = (owner: string, name: string) =>
  invoke<Repository>('add_repository', { owner, name });

export const updateRepository = ({ id, branchPattern, autoPost }: Repository) =>
  invoke<Repository>('update_repository', { id, branchPattern, autoPost });

export const scanNow = (repositoryId?: string) =>
  invoke<{ started: boolean }>('scan_now', { repositoryId });
