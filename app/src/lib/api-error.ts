import { phraseFor } from "@/lib/server-errors";

/**
 * A refusal of the server, with its code besides its phrase. The phrase is to
 * be read and comes translated, so telling a case apart by it would work in
 * one language only; the code does not change.
 */
export interface ApiError extends Error {
  code?: string;
}

export function apiError(code: string, message: string): ApiError {
  const error: ApiError = new Error(phraseFor(code, message));
  error.code = code;
  return error;
}
