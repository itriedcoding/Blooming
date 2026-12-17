import { qs, request } from "@/lib/api";

export interface SearchServer {
  uuid: string;
  name: string;
  status: string;
  suspended: boolean;
  node_name: string;
}

export interface SearchTicket {
  uuid: string;
  subject: string;
  status: string;
  owner_username: string;
}

export interface SearchUser {
  id: string;
  username: string;
  email: string;
  name: string;
}

export interface SearchEgg {
  id: string;
  name: string;
}

export interface SearchNode {
  id: string;
  name: string;
  fqdn: string;
  maintenance: boolean;
}

export interface SearchResults {
  servers: SearchServer[];
  tickets: SearchTicket[];
  users: SearchUser[];
  eggs: SearchEgg[];
  nodes: SearchNode[];
}

export const EMPTY_SEARCH: SearchResults = {
  servers: [],
  tickets: [],
  users: [],
  eggs: [],
  nodes: [],
};

export const searchApi = {
  search: (q: string, signal?: AbortSignal) =>
    request<{ data: SearchResults }>(`/client/search${qs({ q })}`, { signal }),
};
