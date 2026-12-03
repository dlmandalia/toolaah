/** The three DO calls this screen may make. Types come from the generated OpenAPI schema only. */
import type { components, operations } from "../../api/gen";

export type Problem = components["schemas"]["Problem"];
type InProgress = components["schemas"]["InProgress"];
type CreateDoOp = operations["createDo"];
type ApproveDoOp = operations["approveDo"];
type GetDocFileOp = operations["getDocFile"];

/** An int64 id: a number, or a string of digits kept as text so ids above 2^53 stay exact. */
export type Id = number | string;

export type WriteHeader = CreateDoOp["parameters"]["header"] & ApproveDoOp["parameters"]["header"];

type CreateDoBody = CreateDoOp["requestBody"]["content"]["application/json"];

export interface CreateDoArgs {
  header: WriteHeader;
  /** The generated body with its int64 ids widened to `Id`. */
  body: { [K in keyof CreateDoBody]: CreateDoBody[K] extends number[] ? Id[] : Id };
}

export interface ApproveDoArgs {
  path: { id: Id };
  header: WriteHeader;
}

export interface GetDocFileArgs {
  path: { id: Id; n: GetDocFileOp["parameters"]["path"]["n"] };
}

type Saved = CreateDoOp["responses"][201]["content"]["application/json"];
type WriteErrorStatus = Exclude<keyof CreateDoOp["responses"] | keyof ApproveDoOp["responses"], 200 | 201 | 202>;

export type DoWriteResult =
  | { status: 200 | 201; data: Saved }
  | { status: 202; data: InProgress }
  | { status: WriteErrorStatus; error: Problem };

/** The file bytes arrive as a Blob (the schema types octet-stream bodies as string). */
export type DocFileResult =
  | { status: 200; data: Blob }
  | { status: Exclude<keyof GetDocFileOp["responses"], 200>; error: Problem };

/** A network failure rejects the promise; every answer the contract lists resolves. */
export interface DoClient {
  createDo(args: CreateDoArgs): Promise<DoWriteResult>;
  approveDo(args: ApproveDoArgs): Promise<DoWriteResult>;
  getDocFile(args: GetDocFileArgs): Promise<DocFileResult>;
}
