// Contact codes (design 2026-12-06-people-share 2.2). Stubs: package B (people-share-cloud) implements them.

import { ApiError } from "./common";
import type { Responses } from "../contract.gen";

// Package B implements this route; until then it answers notFound.
export const getMyCode = async (): Promise<Responses["getMyCode"]> => {
  throw new ApiError("notFound");
};

// Package B implements this route; until then it answers notFound.
export const resetMyCode = async (): Promise<Responses["resetMyCode"]> => {
  throw new ApiError("notFound");
};

// Package B implements this route; until then it answers notFound.
export const lookupCode = async (): Promise<Responses["lookupCode"]> => {
  throw new ApiError("notFound");
};

// Package B implements this route; until then it answers notFound.
export const addContact = async (): Promise<Responses["addContact"]> => {
  throw new ApiError("notFound");
};
