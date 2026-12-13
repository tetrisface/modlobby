// Only the editor core, Lua and JSON are pulled in; Monaco 0.56 keeps each
// language behind `languages/definitions/<id>/register`, so the rest never
// ships. Its exports map rewrites subpaths, so these are
// `monaco-editor/<path under esm/vs>`.
import * as monaco from 'monaco-editor/editor/editor.api'
import 'monaco-editor/languages/definitions/lua/register'
import { jsonDefaults } from 'monaco-editor/languages/features/json/register'
// `editor.api` is the core alone: every editing feature is a module of its
// own, and without these there was no find, no folding, and no widget for the
// completions and hovers `providers.ts` registers. Each is what a code editor
// is expected to have, or what something here draws through.
import 'monaco-editor/features/codicon/register'
import 'monaco-editor/features/find/register'
import 'monaco-editor/editor/contrib/suggest/browser/suggestController'
import 'monaco-editor/features/hover/register'
import 'monaco-editor/features/folding/register'
import 'monaco-editor/features/comment/register'
import 'monaco-editor/features/multicursor/register'
import 'monaco-editor/features/wordOperations/register'
import 'monaco-editor/features/linesOperations/register'
import 'monaco-editor/features/bracketMatching/register'
import 'monaco-editor/features/wordHighlighter/register'
import 'monaco-editor/features/contextmenu/register'
import 'monaco-editor/features/clipboard/register'
import 'monaco-editor/features/gotoLine/register'
// F8 steps through the Rust check's problems, which are markers already.
import 'monaco-editor/features/gotoError/register'
// Compare's next/previous change (F7) and its accessible view.
import 'monaco-editor/features/diffEditor/register'
import 'monaco-editor/features/stickyScroll/register'
// Format Document (Shift+Alt+F), through the StyLua provider in `providers.ts`.
import 'monaco-editor/features/format/register'
// The command palette (F1, and Ctrl+P from `views/tweaks/keys.ts`) and the
// outline picker (Ctrl+Shift+O), which lists what the Rust check found.
import 'monaco-editor/features/quickCommand/register'
import 'monaco-editor/features/quickOutline/register'
import 'monaco-editor/features/fontZoom/register'
import EditorWorker from 'monaco-editor/editor/editor.worker?worker'
import type { Problem } from '../ipc/bindings/Problem'
import type { Warning } from '../lib/assist'
import type { DocId } from '../lib/tweakspace'

declare global {
	interface Window {
		MonacoEnvironment?: monaco.Environment
	}
}

// Lua has no language service, so the plain editor worker is the only one needed.
self.MonacoEnvironment = { getWorker: () => new EditorWorker() }

// JSON has one, but only its colouring is wanted: the squiggles come from
// the Rust check, as they do for Lua, and everything else the service does
// would want a worker of its own.
jsonDefaults.setModeConfiguration({ tokens: true })

export { monaco }

/** What a document is highlighted as; see `KINDS` in `lib/tweakspace`. */
export type Language = 'lua' | 'json'

const OPTIONS: monaco.editor.IStandaloneEditorConstructionOptions = {
	language: 'lua',
	theme: 'vs-dark',
	automaticLayout: true,
	minimap: { enabled: false },
	scrollBeyondLastLine: false,
	fontSize: 13,
	tabSize: 2,
	renderWhitespace: 'selection',
}

/** StyLua writes tabs, and a tab is two columns wide everywhere we draw one. */
const MODEL_OPTIONS: monaco.editor.ITextModelUpdateOptions = {
	tabSize: 2,
	insertSpaces: false,
}

export function createEditor(
	host: HTMLElement,
	overrides: monaco.editor.IStandaloneEditorConstructionOptions = {},
): monaco.editor.IStandaloneCodeEditor {
	return monaco.editor.create(host, { ...OPTIONS, ...overrides })
}

export function createDiffEditor(
	host: HTMLElement,
	original: string,
	modified: string,
	overrides: monaco.editor.IStandaloneDiffEditorConstructionOptions = {},
	language: Language = 'lua',
): monaco.editor.IStandaloneDiffEditor {
	const editor = monaco.editor.createDiffEditor(host, {
		...OPTIONS,
		readOnly: true,
		renderSideBySide: true,
		...overrides,
	})
	editor.setModel({
		original: monaco.editor.createModel(original, language),
		modified: monaco.editor.createModel(modified, language),
	})
	return editor
}

export function disposeDiff(editor: monaco.editor.IStandaloneDiffEditor): void {
	const model = editor.getModel()
	editor.dispose()
	model?.original.dispose()
	model?.modified.dispose()
}

/*
 * One model per document, kept for as long as the document is.
 *
 * A model is where Monaco keeps the undo history, so switching the editor
 * between models rather than pouring text into one is what lets Ctrl+Z still
 * work after you have looked at another slot and come back -- and what lets
 * the editor be torn down and put back without losing anything. The view
 * state (cursor, scroll, folds) is kept beside it for the same reason.
 *
 * Filed by `modelKey`, since a workspace is one per kind of room.
 */
const models = new Map<string, monaco.editor.ITextModel>()
const ids = new WeakMap<monaco.editor.ITextModel, DocId>()
const keys = new WeakMap<monaco.editor.ITextModel, string>()
const views = new Map<string, monaco.editor.ICodeEditorViewState | null>()

/**
 * Where document `id` of workspace `space` keeps its model. Every document is
 * the workspace's own (`store/tweakspaceInstance`): the same id in another
 * kind of room is another model, with its own undo history. A draft too: the
 * file is shared, but what each room has typed into it since is not.
 */
export function modelKey(space: string, id: DocId): string {
	return `${space}/${id}`
}

/**
 * The document's model, made on first sight and brought up to `text`.
 *
 * Always LF, as the store holds text. Monaco takes a new model's line ending
 * from its text, and from the OS when the text has no line break -- CRLF on
 * Windows. A slot opened empty then hands back every text seeded into it with
 * CRLF, and the store reads that as an edit nobody made.
 */
export function modelFor(
	space: string,
	id: DocId,
	text: string,
	language: Language,
): monaco.editor.ITextModel {
	const key = modelKey(space, id)
	const found = models.get(key)
	if (found) {
		seedModel(found, text)
		return found
	}
	const model = monaco.editor.createModel(
		text,
		language,
		monaco.Uri.from({ scheme: 'tweak', path: `/${key}.${language}` }),
	)
	model.setEOL(monaco.editor.EndOfLineSequence.LF)
	model.updateOptions(MODEL_OPTIONS)
	models.set(key, model)
	ids.set(model, id)
	keys.set(model, key)
	return model
}

/** Shows a document, remembering where the reader was in the last one. */
export function switchModel(
	editor: monaco.editor.IStandaloneCodeEditor,
	space: string,
	id: DocId,
	text: string,
	language: Language,
): void {
	const current = editor.getModel()
	const leaving = current ? keys.get(current) : undefined
	if (leaving !== undefined) views.set(leaving, editor.saveViewState())
	const key = modelKey(space, id)
	if (leaving === key) {
		seedModel(current!, text)
		return
	}
	editor.setModel(modelFor(space, id, text, language))
	const view = views.get(key)
	if (view) editor.restoreViewState(view)
}

/** Which document a model is, for an edit that arrives through the model. */
export function idOfModel(model: monaco.editor.ITextModel): DocId {
	return (ids.get(model) ??
		model.uri.path.slice(1).replace(/\.\w+$/, '')) as DocId
}

/**
 * The squiggles: red where the text stops making sense, per the Rust check;
 * yellow along a line the game would skip.
 */
export function setProblems(
	model: monaco.editor.ITextModel,
	problems: Problem[],
	warnings: Warning[] = [],
): void {
	monaco.editor.setModelMarkers(model, 'check', [
		...problems.map((problem) => ({
			severity: monaco.MarkerSeverity.Error,
			message: problem.message,
			startLineNumber: problem.line,
			startColumn: problem.column,
			endLineNumber: problem.endLine,
			endColumn: problem.endColumn,
		})),
		...warnings.map((warning) => ({
			severity: monaco.MarkerSeverity.Warning,
			message: warning.message,
			startLineNumber: warning.line,
			startColumn: 1,
			endLineNumber: warning.line,
			endColumn: model.getLineMaxColumn(warning.line),
		})),
	])
}

/**
 * Forgets a document's model. A draft is a file every room shares, so a
 * deleted one goes from every workspace.
 */
export function dropModel(space: string, id: DocId): void {
	const dropped = id.startsWith('draft:')
		? [...models]
				.filter(([, model]) => ids.get(model) === id)
				.map(([key]) => key)
		: [modelKey(space, id)]
	for (const key of dropped) {
		models.get(key)?.dispose()
		models.delete(key)
		views.delete(key)
	}
}

/**
 * Replaces a model's text through the edit stack rather than `setValue`, so
 * a reload or a format that clobbers work is still one Ctrl+Z away.
 */
export function seedModel(model: monaco.editor.ITextModel, text: string): void {
	if (model.getValue() === text) return
	model.pushStackElement()
	model.pushEditOperations(
		[],
		[{ range: model.getFullModelRange(), text }],
		() => null,
	)
	model.pushStackElement()
}
