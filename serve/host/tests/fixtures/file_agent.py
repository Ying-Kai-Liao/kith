"""ACP fixture using the host's stdio files MCP server of its launch (a kith agent's `_meta`), including resumed sessions."""
import json
import os
import subprocess
import sys
from pathlib import Path

sessions = {}

def send(value):
    print(json.dumps(value), flush=True)

def say(params, text):
    send({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':params['sessionId'],'update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':text}}}})

def prompt(message):
    params = message['params']
    # A room gives its only agent another turn after its reply. Pass it, as an agent with nothing new to answer does:
    # otherwise every turn sends the files again until the room's turn budget is spent.
    if 'No new messages in the room since your last turn.' in params['prompt'][0]['text']:
        say(params, '(pass)')
        return {'stopReason':'end_turn'}
    session = sessions[params['sessionId']]
    tool = session['_meta']['claudeCode']['options']['mcpServers']['kith-files']
    with subprocess.Popen([tool['command'], *tool['args']], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=os.environ.copy()) as mcp:
        sequence = 0
        def request(method, arguments):
            nonlocal sequence
            sequence += 1
            mcp.stdin.write(json.dumps({'jsonrpc':'2.0', 'id':sequence, 'method':method, 'params':arguments}) + '\n')
            mcp.stdin.flush()
            return json.loads(mcp.stdout.readline())['result']
        request('initialize', {'protocolVersion':'2025-06-18', 'capabilities':{}, 'clientInfo':{'name':'file-test','version':'1'}})
        tools = request('tools/list', {})['tools']
        assert any(tool['name'] == 'send_file' for tool in tools)
        text = params['prompt'][0]['text']
        results = []
        if 'invalid-files' in text:
            for path in ['missing', '.', 'oversized']:
                results.append(request('tools/call', {'name':'send_file', 'arguments':{'path':path}}))
        elif 'multi-files' in text:
            for paths in [['report.pdf', '.hidden', 'empty'], ['empty', 'missing', 'report.pdf']]:
                results.append(request('tools/call', {'name':'send_file', 'arguments':{'paths':paths}}))
        else:
            paths = ['binary.dat', '.hidden', 'empty', 'report.pdf']
            for path in paths:
                results.append(request('tools/call', {'name':'send_file', 'arguments':{'path':path}}))
        Path(session['cwd'], 'file-results.json').write_text(json.dumps(results))
        mcp.stdin.close()
    if 'files-only' not in text:
        say(params, 'The files are ready.')
    return {'stopReason':'end_turn'}

for line in sys.stdin:
    message = json.loads(line)
    method = message.get('method')
    if method == 'initialize':
        result = {'protocolVersion':1,'agentCapabilities':{'loadSession':True}}
    elif method in ['session/new', 'session/load']:
        session_id = message['params'].get('sessionId', 'file-test-' + str(len(sessions)))
        sessions[session_id] = message['params']
        if method == 'session/load': Path(message['params']['cwd'], 'resumed').touch()
        result = {'sessionId':session_id, 'modes':{'currentModeId':'default'}}
    elif method == 'session/prompt':
        result = prompt(message)
    else:
        continue
    send({'jsonrpc':'2.0','id':message['id'],'result':result})
