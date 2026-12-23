import { invoke } from '@tauri-apps/api/core';
import type { Page } from '../settings/api';

export type LessonStatus = 'proposed' | 'accepted' | 'retired';

export interface Evidence {
  source: 'file' | 'reviewComment' | 'issueComment' | 'review' | 'reaction' | 'commit';
  reference: string;
  author: string | null;
  excerpt: string;
}

export type LessonOrigin = 'document' | 'feedback' | 'correction' | 'fix';

export interface CommentResults {
  changed: number;
  unchanged: number;
  removed: number;
}

export interface LessonRecord extends CommentResults {
  raised: number;
}

export interface Lesson {
  id: string;
  repositoryId: string;
  status: LessonStatus;
  text: string;
  path: string | null;
  evidence: Evidence[];
  createdAt: string;
  origin: LessonOrigin | null;
  record: LessonRecord;
  notHelping: boolean;
}

export const listLessons = (repositoryId: string, status: LessonStatus, page: number) =>
  invoke<Page<Lesson>>('list_lessons', { repositoryId, status, page });

export const commentResults = (repositoryId: string) =>
  invoke<CommentResults>('comment_results', { repositoryId });

export const acceptLesson = (id: string) => invoke<Lesson>('accept_lesson', { id });

export const retireLesson = (id: string) => invoke<Lesson>('retire_lesson', { id });

export const editLesson = (id: string, text: string, path: string) =>
  invoke<Lesson>('edit_lesson', { id, text, path });

export const deleteLesson = (id: string) => invoke<void>('delete_lesson', { id });
