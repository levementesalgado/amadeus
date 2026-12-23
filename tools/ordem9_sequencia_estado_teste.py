#!/usr/bin/env python3
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from ordem9_sequencia_estado import escore
p = {"prompt": "a gravidade mantém os planetas em órbita", "entidades": ["gravidade", "planetas", "órbita"]}
bom = "a gravidade mantém os planetas em órbita ao redor do sol. os planetas seguem trajetórias estáveis."
ruim = "21 21 21 palavra palavra palavra palavra palavra palavra"
assert escore(p, bom) > escore(p, ruim)
print("ok")
