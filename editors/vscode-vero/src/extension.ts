import * as vscode from 'vscode';
import { LanguageClient } from 'vscode-languageclient/node';

let client: LanguageClient | undefined;

async function start() {
  const config = vscode.workspace.getConfiguration('vero.server');
  if (!config.get<boolean>('enable')) return;

  client = new LanguageClient(
    'vero', 'Vero',
    { command: config.get<string>('path', 'vero'), args: ['lsp'] },
    { documentSelector: [{ scheme: 'file', language: 'vero' }] },
  );
  await client.start();
}

export function activate(context: vscode.ExtensionContext) {
  if (vscode.workspace.isTrusted) return start();
  context.subscriptions.push(vscode.workspace.onDidGrantWorkspaceTrust(start));
}

export function deactivate() {
  return client?.stop();
}
