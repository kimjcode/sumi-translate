"""離線實驗：把 OpenCC 的台灣詞彙表（TWPhrases，Apache-2.0）套在三輪盲評的英翻中譯文上，
列出每一處替換並統計大陸用語剩餘次數。只讀 private/out 的盲評檔，輸出只有詞語與短上下文。
用法：cd spike/apple-translation/private/out && python3 -I ../../twp_eval.py（需 pip3 install opencc）
"""
import re, os, json, difflib, collections, tempfile, opencc
D=os.path.join(os.path.dirname(opencc.__file__),'clib','share','opencc','TWPhrases.ocd2')
cfg={"name":"t2twp-only","segmentation":{"type":"mmseg","dict":{"type":"ocd2","file":D}},
     "conversion_chain":[{"dict":{"type":"ocd2","file":D}}]}
_f=tempfile.NamedTemporaryFile('w',suffix='.json',delete=False); json.dump(cfg,_f); _f.close()
cc=opencc.OpenCC(_f.name)
rounds=[('r1','blind.md','blind-key.md'),('r2','daily/blind.md','daily/blind-key.md'),
        ('r3t','round3-tech/blind.md','round3-tech/blind-key.md'),('r3d','round3-daily/blind.md','round3-daily/blind-key.md')]
def norm(e):
    if 'Google' in e: return 'Google'
    mode='high' if ('高品質' in e) else 'low'
    if 'zh-TW' in e: return None  # 與 zh-Hant 逐字相同，去重
    return 'Apple-'+mode
items=[]
for r,md,key in rounds:
    rows={}
    for l in open(key,encoding='utf-8'):
        m=re.match(r'\| (\d+) \|',l)
        if m:
            c=[x.strip() for x in l.strip().strip('|').split('|')]
            rows[int(c[0])]=(c[1],c[2:])
    t=open(md,encoding='utf-8').read()
    for sec in t.split('\n## ')[1:]:
        n=int(sec.split('\n',1)[0]); b=re.findall(r'```\n(.*?)\n```',sec,re.S)
        d,engs=rows[n]
        if not d.startswith('en→zh'): continue
        for e,txt in zip(engs,b[1:1+len(engs)]):
            ne=norm(e)
            if ne: items.append((r,n,ne,txt))
pairs=collections.defaultdict(lambda: collections.Counter())
changed=collections.Counter(); total=collections.Counter()
ctx={}
for r,n,e,txt in items:
    out=cc.convert(txt); total[e]+=1
    if out!=txt: changed[e]+=1
    sm=difflib.SequenceMatcher(None,txt,out)
    for op,i1,i2,j1,j2 in sm.get_opcodes():
        if op=='equal': continue
        # 擴到前後各 2 字當上下文
        a,b=txt[max(0,i1-2):i2+2], out[max(0,j1-2):j2+2]
        k=(txt[i1:i2],out[j1:j2]); pairs[k][e]+=1; ctx.setdefault(k,[]).append(f'{r}#{n}:{a}→{b}')
print('譯文份數',dict(total),'有改動',dict(changed))
for k,v in sorted(pairs.items(), key=lambda x:-sum(x[1].values())):
    print(f'{k[0]}→{k[1]}', dict(v), ' | ', '；'.join(ctx[k][:3]))

MAINLAND=['超時','構建','響應','回滾','併發','質量','掛起','滾動','配置','文檔','默認','內存','服務器','數據','視頻','網絡','打印','光標','設備','固件','程序','連接','用戶','卸載','添加','字符串','函數','線程','信息','設置','創建','禁用','聯繫','主板','句柄','循環']
SUPP={'超時':'逾時','構建':'建置','響應':'回應','滾動':'捲動','併發':'並行'}
def supp(s):
    for a,b in SUPP.items(): s=s.replace(a,b)
    return s
def count(txts): return sum(sum(t.count(w) for w in MAINLAND) for t in txts)
print('\n大陸用語出現次數（清單 %d 詞）'%len(MAINLAND))
for e in ['Apple-high','Apple-low','Google']:
    raw=[t for r,n,ee,t in items if ee==e]
    a=[cc.convert(t) for t in raw]; b=[supp(t) for t in a]
    left=collections.Counter(w for t in b for w in MAINLAND if w in t)
    print(f'  {e}: 原始 {count(raw)} → OpenCC {count(a)} → 加補充 5 詞 {count(b)}；剩下 {dict(left)}')

print('\n補充 5 詞的替換位置')
for r,n,e,t in items:
    a=cc.convert(t)
    for w in SUPP:
        i=a.find(w)
        while i>=0:
            print(f'  {r}#{n} {e}: …{a[max(0,i-4):i+len(w)+4]}… → {SUPP[w]}'); i=a.find(w,i+1)
