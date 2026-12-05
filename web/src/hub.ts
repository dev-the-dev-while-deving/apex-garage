// The share hub, browser side: lists of builds players shared, getting one into your collection, sharing your
// own, rating and reporting. The server rebuilds and measures every shared build, so its class is the server's.

import { api } from './account.ts';
import type { SharedBuild } from './share.ts';

export interface HubItem {
  id: string;
  author: string;
  author_name: string;
  name: string;
  car: string;
  class: string;
  pi: number;
  /// Paint, pattern and stripe colour, as JSON, for the card's swatch.
  swatch: string;
  created: number;
  downloads: number;
  star_sum: number;
  votes: number;
  /// Fuel use on the NEDC drive cycle, measured by the server (null for builds shared before it was measured).
  l_per_100km?: number | null;
  mj_per_km?: number | null;
}

export interface HubQuery { sort?: 'top' | 'new' | 'downloads' | 'efficient'; class?: string; car?: string; q?: string; offset?: number; author?: string }

export function listHub(q: HubQuery): Promise<{ items: HubItem[]; more: boolean }> {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(q)) if (v !== undefined && v !== '') p.set(k, String(v));
  return api('GET', `/hub?${p}`);
}

/// One shared build with everything needed to put it on (counts as a download).
export const getHubBuild = (id: string) => api<HubItem & { payload: SharedBuild }>('GET', `/hub/${id}?get=1`);
export const publishBuild = (payload: SharedBuild) => api<{ id: string }>('POST', '/hub', { payload });
export const rateBuild = (id: string, stars: number) => api<{ star_sum: number; votes: number }>('POST', `/hub/${id}/rate`, { stars });
export const reportBuild = (id: string) => api('POST', `/hub/${id}/report`);
export const removeBuild = (id: string) => api('DELETE', `/hub/${id}`);

/// Average stars shown on a card (no votes: none).
export const stars = (i: Pick<HubItem, 'star_sum' | 'votes'>) => (i.votes ? i.star_sum / i.votes : null);
