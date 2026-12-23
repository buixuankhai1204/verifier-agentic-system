import { invoke } from '@tauri-apps/api/core';
import type { Page } from '../settings/api';

export type ReviewStatus =
  'queued' | 'running' | 'draft' | 'posting' | 'posted' | 'stale' | 'failed';

export type Severity = 'blocker' | 'shouldFix' | 'nit' | 'question';

export type Complexity = 'low' | 'medium' | 'high';

export interface Review {
  id: string;
  number: number;
  title: string;
  headSha: string;
  createdAt: string;
  status: ReviewStatus;
  reason: string | null;
  summary: string;
  filesRead: string[];
  filesSkipped: string[];
  relatedSkipped: string[];
  checksApplied: string[];
  notes: string[];
  complexity?: Complexity | null;
  routedModel?: string | null;
}

export interface ListedReview extends Review {
  repository: string;
}

export interface TrailStep {
  role: 'cause' | 'through' | 'breaks' | 'fix';
  path: string;
  line: number;
  side: 'left' | 'right';
  checked: boolean;
}

export interface Finding {
  id: string;
  severity: Severity;
  rejectionReason: string | null;
  path: string | null;
  line: number | null;
  side: 'left' | 'right' | null;
  scenario: string | null;
  body: string;
  trail: TrailStep[];
  lesson: string | null;
}

export interface RepositoryScan {
  repositoryId: string;
  dailyLimitReached: boolean;
  error: string | null;
}

export interface ScanStatus {
  scanning: boolean;
  lastFinishedAt: string | null;
  repositories: Page<RepositoryScan>;
}

export const scanStatus = (page: number) => invoke<ScanStatus>('scan_status', { page });

export const reviewNow = (reviewId: string) => invoke<Review>('review_now', { reviewId });

export const editComment = (findingId: string, body: string) =>
  invoke<Finding>('edit_comment', { findingId, body });

export const removeComment = (findingId: string) => invoke<null>('remove_comment', { findingId });

export const postReview = (reviewId: string) => invoke<Review>('post_review', { reviewId });

const FINDINGS_PER_CALL = 100;

export const listReviews = (page: number, status: ReviewStatus | null = null) =>
  invoke<Page<ListedReview>>('list_reviews', status === null ? { page } : { page, status });

export async function allFindings(reviewId: string) {
  const findings: Finding[] = [];
  for (let page = 1; ; page += 1) {
    const found = await invoke<Page<Finding>>('list_findings', {
      reviewId,
      page,
      perPage: FINDINGS_PER_CALL,
    });
    findings.push(...found.items);
    if (found.items.length === 0 || findings.length >= found.total) {
      return findings;
    }
  }
}

export interface ReviewStep {
  id: string;
  position: number;
  tool: string;
  target: string;
  outcome: string;
}

export interface StepPage extends Page<ReviewStep> {
  truncated: boolean;
}

export const listReviewSteps = (reviewId: string, page: number) =>
  invoke<StepPage>('list_review_steps', { reviewId, page });
