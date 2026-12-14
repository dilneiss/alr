# ALR Playground examples

The [100-app kit](kit-jev/) is included under the [MIT License](../LICENSE).
The MIT license covers the kit code. Bundled third-party assets remain subject to their respective terms.
Service credentials and hosting requirements for standalone apps are separate from the software license.

## Run locally

Start the ALR Playground from the repository root and open [the catalog](http://127.0.0.1:3000/kit).
The catalog lists 17 interactive projects and 83 decision models. The Playground executes the models
with the local Rust engine. The standalone Node apps have their own setup and service dependencies.

```bash
alr playground --port 3000
```

## Send a typed request

```bash
curl -X POST http://127.0.0.1:3000/api/v1/decisions \
  -H 'Content-Type: application/json' \
  -d '{"state":{"tarefa":"Cliente: integra com Clinicorp? uso em 3 unidades"},
       "questions":{"quer_comprar":{"type":"noul","instructions":"Intencao real de compra?"}}}'
```
