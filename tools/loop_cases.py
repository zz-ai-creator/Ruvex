"""Fixed loop cases with independent expected values and a traceable body matrix."""

CASES = [
    ("1;while(0)42", "undefined"),
    ("do{42}while(0)", "42"),
    ("let n=0;do n++;while(n<42)n", "42"),
    ("let n=0;while(n<42)n++;n", "42"),
    ("for(;;){42;break}", "42"),
    ("for(let i=0;i<3;i++)i", "2"),
    ("for(let i=0;i<3;i++){i;continue}", "2"),
    ("let i=0;while(++i<4){if(i===3)continue;42}", "undefined"),
    ("let i=0;while(++i<4){42;var x=i}", "42"),
    ("let i=0;while(++i<4){42;break}", "42"),
    ("for(var i=0;i<4;i++);i", "4"),
    ("for(let i=0;i<4;i++);typeof i==='undefined'", "true"),
    ("let i=42;for(let i=0;i<3;i++);i", "42"),
    ("let i=42;for(let i=i;i<3;i++);", "runtime-ReferenceError"),
    ("for(const i=0;i<3;i++);", "runtime-TypeError"),
    ("for(let i=0;i<1;i++){var i}", "parse-SyntaxError"),
    ("let n=0;for(let i=0,j=3;i<j;i++,j--)n+=i+j;n", "6"),
    ("let n=0;for(n=1,n++;n++,n<6;n++,n++);n", "6"),
    ("let n=0;for(;n<3;){n++;continue}n", "3"),
    ("let n=0;do{n++;continue}while(n<4);n", "4"),
    ("let a=[];for(var i=0;i<3;i++)a.push(()=>i);a[0]()+a[2]()", "6"),
    ("let a=[];for(let i=0;i<3;i++)a.push(()=>i);a[0]()+a[2]()", "2"),
    ("let a=[];for(let i=0;i<3;i++)a.push(()=>++i);a[0]()+a[0]()+a[2]()", "6"),
    ("let f;for(let i=0,g=()=>i;i<3;i++)f=g;f()", "0"),
    ("let f;for(let i=1;i<4;i++)if(i===2)f=()=>i;f()", "2"),
    ("let f;for(let i=0;(f=()=>i)&&i<3;i++);f()", "3"),
    ("let a=[];for(let i=0;i<3;a.push(()=>i),i++);a[0]()+a[2]()", "4"),
    ("let a=[];let i=0;while(i<3){let x=i++;a.push(()=>x)}a[0]()+a[2]()", "2"),
    ("let a=[];for(let i=0;i<3;i++){try{throw i}catch(e){a.push(()=>e)}}a[0]()+a[1]()", "1"),
    ("let n=0;for(let i=0;i<3;i++){try{continue}finally{n+=i}}n", "3"),
    ("let n=0;for(let i=0;i<3;i++){try{break}finally{n+=i;continue}}n", "3"),
    ("let n=0;for(let i=0;i<3;i++){try{continue}finally{n+=i;break}}n", "0"),
]


def corpus():
    rows = CASES.copy()
    for n in range(1, 9):
        for head, tail in (
            (f"for(let i=0;i<{n};i++)", ""),
            (f"let i=-1;while(++i<{n})", ""),
            ("let i=-1;do", f"while(i+1<{n});"),
        ):
            for mode in ("skip", "stop", "select", "cleanup"):
                prefix = "i++;" if head.endswith("do") else ""
                body = {
                    "skip": "if(i===2)continue;s=s*10+i;",
                    "stop": "if(i===3)break;s=s*10+i;",
                    "select": "switch(i){case 2:continue;case 3:break;default:s=s*10+i}",
                    "cleanup": "try{if(i===2)continue;if(i===5)break;s+=i}finally{s+=10}",
                }[mode]
                source = f"let s=0;{head}{{{prefix}{body}}}{tail}s"
                if mode == "cleanup":
                    expected = 10*min(6, n) + sum(i for i in range(min(n, 5)) if i != 2)
                else:
                    chosen = {"skip": [2], "stop": [], "select": [2, 3]}[mode]
                    end = min(3, n) if mode == "stop" else n
                    expected = int("".join(str(i) for i in range(end) if i not in chosen))
                rows.append((source, str(expected)))
    return rows
