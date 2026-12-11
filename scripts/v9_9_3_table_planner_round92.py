#!/usr/bin/env python3
"""Batched float32 R88-compatible planner for source-bound R92 training.

The learned parameter names and shapes are exactly those of TemplatePlan.
Only the fit-derived program shapes and their device-local indexing metadata
are added; none is a parameter or a state_dict buffer. No dataset is opened.
"""
from __future__ import annotations

import argparse
import json
import math

import torch
from torch.nn import functional as F

from v9_9_3_train_numeric_templates_round88 import (
    CONSTANTS, D, LEX, OPS, R, TemplatePlan,
)


MAX_SLOTS = 12
MAX_STEPS = 6


def _shape(raw):
    if not 1 <= len(raw) <= MAX_STEPS:
        raise ValueError("Template step budget")
    result, slots = [], set()
    for step, (op, left, right) in enumerate(raw):
        if (not isinstance(op, int) or isinstance(op, bool)
                or not 0 <= op < len(OPS) or op == 4 and step + 1 != len(raw)):
            raise ValueError("Invalid template operation")
        args = []
        for kind, value in (left, right):
            if (not isinstance(kind, int) or isinstance(kind, bool)
                    or not isinstance(value, int) or isinstance(value, bool)
                    or value < 0):
                raise ValueError("Invalid template argument")
            if kind == 0 and value < MAX_SLOTS:
                slots.add(value)
            elif kind == 1 and value < len(CONSTANTS):
                pass
            elif kind == 2 and value < step:
                pass
            else:
                raise ValueError("Unsupported or forward template argument")
            args.append((kind, value))
        result.append((op, *args))
    if not slots or slots != set(range(len(slots))):
        raise ValueError("Noncanonical template slots")
    used, pending = set(), [len(result) - 1]
    while pending:
        step = pending.pop()
        if step in used:
            continue
        used.add(step)
        pending.extend(value for kind, value in result[step][1:] if kind == 2)
    if len(used) != len(result):
        raise ValueError("Dead template instruction")
    return tuple(result), len(slots)


class BatchTemplatePlan(TemplatePlan):
    """Vectorized counterpart of the scalar R88 model, with the same tensors."""

    def __init__(self, templates):
        normalized = [_shape(shape) for shape in templates]
        if not 1 <= len(normalized) <= 1024:
            raise ValueError("Template inventory budget")
        shapes = tuple(shape for shape, _ in normalized)
        if len(set(shapes)) != len(shapes):
            raise ValueError("Duplicate template")
        super().__init__(len(shapes))
        self.shapes = shapes
        self.slot_counts = tuple(count for _, count in normalized)
        # Ordinary Python attributes: they never enter state_dict or exports.
        self._device_metadata = {}

    def _metadata(self, device):
        key = (device.type, device.index)
        if key not in self._device_metadata:
            operations, kinds, values, steps = [], [], [], []
            for shape in self.shapes:
                padding = [(0, (1, 0), (1, 0))] * (MAX_STEPS - len(shape))
                padded = [*shape, *padding]
                operations.append([step[0] for step in padded])
                kinds.append([[a[0], b[0]] for _, a, b in padded])
                values.append([[a[1], b[1]] for _, a, b in padded])
                steps.append(len(shape))
            self._device_metadata[key] = {
                "operations": torch.tensor(operations, dtype=torch.long, device=device),
                "kinds": torch.tensor(kinds, dtype=torch.long, device=device),
                "values": torch.tensor(values, dtype=torch.long, device=device),
                "steps": torch.tensor(steps, dtype=torch.long, device=device),
                "slots": torch.tensor(self.slot_counts, dtype=torch.long, device=device),
                "slot_indices": torch.arange(MAX_SLOTS, device=device),
                "off_diagonal": ~torch.eye(MAX_SLOTS, dtype=torch.bool, device=device),
            }
        return self._device_metadata[key]

    @staticmethod
    def _float32(tensor):
        if tensor.dtype != torch.float32:
            raise ValueError("Batched planner requires float32 without autocast")
        return tensor

    def encode_batch(self, batch):
        """Encode q[B,128], ql[B,256], n[B,N,518], nl[B,N,512] and mask[B,N]."""
        q, ql, n, nl, mask = (batch[key] for key in
                              ("q", "ql", "n", "nl", "mention_mask"))
        if q.ndim != 2 or q.shape[1] != 128 or n.ndim != 3:
            raise ValueError("Batched query/mention dimensions")
        count, mentions = n.shape[:2]
        if (count < 1 or mentions < 1 or q.shape[0] != count
                or ql.shape != (count, LEX) or n.shape[-1] != 518
                or nl.shape != (count, mentions, LEX * 2)
                or mask.shape != (count, mentions) or mask.dtype != torch.bool):
            raise ValueError("Batched feature inventory")
        for value in (q, ql, n, nl):
            self._float32(value)
        if (any(value.device != q.device for value in (ql, n, nl, mask))
                or q.device != self.query.weight.device):
            raise ValueError("Batched feature device mismatch")
        if not bool(mask.any(dim=1).all()):
            raise ValueError("A batch item has no numeric mentions")
        self._float32(self.query.weight)
        query = self._float32(self.query(torch.cat((q, ql), dim=-1))).tanh()
        hidden = self.mention(torch.cat((
            n, nl, query[:, None, :].expand(-1, mentions, -1)), dim=-1)).tanh()
        hidden = hidden.masked_fill(~mask[:, :, None], 0)
        attention = self.att(hidden).squeeze(-1).masked_fill(~mask, float("-inf"))
        pooled = (hidden * attention.softmax(dim=1)[:, :, None]).sum(dim=1)
        context = self.context(torch.cat((query, pooled), dim=-1)).tanh()
        rank = self.template_rank(context).log_softmax(dim=-1)
        return {"context": context, "mentions": hidden, "rank": rank, "mask": mask}

    def bind_batch(self, enc, template_ids):
        """Return Bx12 slot bindings; padded mentions and slots have zero probability."""
        context, hidden, mask = enc["context"], enc["mentions"], enc["mask"]
        batch_size, mention_count = hidden.shape[:2]
        if (template_ids.shape != (batch_size,) or template_ids.dtype != torch.long
                or template_ids.device != context.device):
            raise ValueError("Template ID batch")
        meta = self._metadata(context.device)
        counts = meta["slots"].index_select(0, template_ids)
        slot_mask = meta["slot_indices"][None, :] < counts[:, None]
        template = self.templates(template_ids)
        queries = self._float32(self.slot_query(torch.cat((
            context[:, None, :].expand(-1, MAX_SLOTS, -1),
            template[:, None, :].expand(-1, MAX_SLOTS, -1),
            self.slots.weight[None, :, :].expand(batch_size, -1, -1),
        ), dim=-1))).tanh()
        unary = torch.bmm(queries, hidden.transpose(1, 2)) / 8
        unary = unary.masked_fill(~slot_mask[:, :, None], 0)
        left = self.left(hidden).masked_fill(~mask[:, :, None], 0)
        right = self.right(hidden).masked_fill(~mask[:, :, None], 0)
        gate = self.gate(torch.cat((
            queries[:, :, None, :].expand(-1, -1, MAX_SLOTS, -1),
            queries[:, None, :, :].expand(-1, MAX_SLOTS, -1, -1),
        ), dim=-1)).tanh()
        pair_mask = (slot_mask[:, :, None] & slot_mask[:, None, :]
                     & meta["off_diagonal"][None, :, :])
        gate = gate.masked_fill(~pair_mask[:, :, :, None], 0)

        def probabilities(logits):
            return (logits.masked_fill(~mask[:, None, :], float("-inf")).softmax(dim=-1)
                    * slot_mask[:, :, None])

        probability = probabilities(unary)
        scale = (2 * math.sqrt(R) * (counts - 1).clamp_min(1).to(context.dtype))[:, None, None]
        # Exactly the two updates used by scalar R88 and the native Rust path.
        for _ in range(2):
            expected_right = torch.bmm(probability, right)
            expected_left = torch.bmm(probability, left)
            message = (torch.einsum("bijr,bjr,bkr->bik", gate, expected_right, left)
                       + torch.einsum("bjir,bjr,bkr->bik", gate, expected_left, right))
            probability = probabilities(unary + message / scale)
        if probability.shape != (batch_size, MAX_SLOTS, mention_count):
            raise AssertionError("Binding shape changed")
        return {"unary": unary, "left": left, "right": right, "gate": gate,
                "probability": probability, "slot_mask": slot_mask}

    def score_batch(self, enc, template_ids, assignments):
        """Score B complete programs, with padded source-slot assignments[B,12]."""
        context, hidden = enc["context"], enc["mentions"]
        batch_size, mention_count = hidden.shape[:2]
        if (assignments.shape != (batch_size, MAX_SLOTS) or assignments.dtype != torch.long
                or assignments.device != context.device):
            raise ValueError("Assignment batch")
        binding = self.bind_batch(enc, template_ids)
        slot_mask = binding["slot_mask"]
        selected = assignments.masked_fill(~slot_mask, 0)
        if not bool(((selected >= 0) & (selected < mention_count)).all()):
            raise ValueError("Assignment index outside mention inventory")
        if not bool((enc["mask"].gather(1, selected) | ~slot_mask).all()):
            raise ValueError("Assignment selects a padded mention")
        count = slot_mask.sum(dim=1).to(context.dtype)
        unary = (binding["unary"].gather(2, selected[:, :, None]).squeeze(-1)
                 * slot_mask).sum(dim=1) / count
        chosen_left = binding["left"].gather(
            1, selected[:, :, None].expand(-1, -1, R))
        chosen_right = binding["right"].gather(
            1, selected[:, :, None].expand(-1, -1, R))
        pair = torch.einsum("bir,bijr,bjr->b", chosen_left, binding["gate"], chosen_right)
        pair = pair / (2 * math.sqrt(R) * (count * (count - 1)).clamp_min(1))
        chosen = hidden.gather(1, selected[:, :, None].expand(-1, -1, D))
        meta = self._metadata(context.device)
        operations = meta["operations"].index_select(0, template_ids)
        kinds = meta["kinds"].index_select(0, template_ids)
        values = meta["values"].index_select(0, template_ids)
        steps = meta["steps"].index_select(0, template_ids)
        nodes = []
        for step in range(MAX_STEPS):
            previous = torch.stack(nodes, dim=1) if nodes else None

            def operand(side):
                kind, value = kinds[:, step, side], values[:, step, side]
                source = chosen.gather(
                    1, value.clamp_max(MAX_SLOTS - 1)[:, None, None].expand(-1, 1, D)
                ).squeeze(1)
                constant = self.constants(value.clamp_max(len(CONSTANTS) - 1))
                reference = (torch.zeros_like(context) if previous is None else previous.gather(
                    1, value.clamp_max(step - 1)[:, None, None].expand(-1, 1, D)
                ).squeeze(1))
                return torch.where(kind[:, None] == 0, source,
                                   torch.where(kind[:, None] == 1, constant, reference))

            left, right = operand(0), operand(1)
            operation = operations[:, step]
            commutative = ((operation == 0) | (operation == 2))[:, None]
            x = torch.where(commutative, left + right, left)
            y = torch.where(commutative, (left - right).abs(), right)
            node = self.compose(torch.cat((
                context, x, y, left * right, self.ops(operation)), dim=-1)).tanh()
            nodes.append(node.masked_fill(~(step < steps)[:, None], 0))
        nodes = torch.stack(nodes, dim=1)
        final = nodes.gather(1, (steps - 1)[:, None, None].expand(-1, 1, D)).squeeze(1)
        mean = nodes.sum(dim=1) / steps.to(context.dtype)[:, None]
        result = (enc["rank"].gather(1, template_ids[:, None]).squeeze(1) + unary + pair
                  + self.final(torch.cat((context, final, mean), dim=-1)).squeeze(-1))
        return self._float32(result)

    def loss_batch(self, batch, template_ids, targets, contrast_ids, assignments, contrast_mask):
        """Mean class CE + set-valued slot NLL + positive-first contrastive CE."""
        enc = self.encode_batch(batch)
        binding = self.bind_batch(enc, template_ids)
        if targets.dtype != torch.bool or targets.shape != binding["probability"].shape:
            raise ValueError("Binding target dimensions")
        slot_mask = binding["slot_mask"]
        allowed = targets & enc["mask"][:, None, :] & slot_mask[:, :, None]
        if not bool((allowed.any(dim=-1) | ~slot_mask).all()):
            raise ValueError("A supervised slot has no valid target")
        mass = (binding["probability"] * allowed).sum(dim=-1).clamp_min(1e-12)
        binding_loss = ((-mass.log() * slot_mask).sum(dim=1)
                        / slot_mask.sum(dim=1)).mean()
        class_loss = F.nll_loss(enc["rank"], template_ids)
        batch_size = template_ids.shape[0]
        if (contrast_ids.ndim != 2 or contrast_ids.shape[0] != batch_size
                or contrast_ids.shape[1] < 1 or contrast_ids.dtype != torch.long
                or contrast_mask.shape != contrast_ids.shape or contrast_mask.dtype != torch.bool
                or assignments.shape != (*contrast_ids.shape, MAX_SLOTS)
                or assignments.dtype != torch.long):
            raise ValueError("Contrastive candidate dimensions")
        if not bool(contrast_mask[:, 0].all() & (contrast_ids[:, 0] == template_ids).all()):
            raise ValueError("The first contrastive column must be the positive program")
        width = contrast_ids.shape[1]
        active = contrast_mask.reshape(-1)
        owners = torch.arange(batch_size, device=template_ids.device)[:, None].expand(
            -1, width).reshape(-1)[active]
        expanded = {name: tensor.index_select(0, owners) for name, tensor in enc.items()}
        scores = self.score_batch(
            expanded, contrast_ids.reshape(-1)[active],
            assignments.reshape(-1, MAX_SLOTS)[active])
        logits = scores.new_full((batch_size * width,), float("-inf")).masked_scatter(
            active, scores).reshape(batch_size, width)
        contrast_loss = F.cross_entropy(
            logits, torch.zeros(batch_size, dtype=torch.long, device=logits.device))
        return self._float32(class_loss + binding_loss + contrast_loss)


def self_test(device="cpu"):
    """Compare batched values/loss/gradients with independent scalar R88 execution."""
    device = torch.device(device)
    if device.type == "cuda" and not torch.cuda.is_available():
        raise RuntimeError("CUDA self-test requested but unavailable")
    shapes = [
        [(0, (0, 0), (0, 1))],
        [(1, (0, 0), (0, 1)), (3, (2, 0), (0, 1))],
        [(0, (0, 0), (1, 1)), (2, (2, 0), (0, 1)), (3, (2, 1), (0, 2))],
        [(4, (0, 0), (1, 12))],
        [(0, (0, 0), (0, 1)), (0, (0, 2), (0, 3)),
         (2, (2, 0), (2, 1)), (3, (2, 2), (1, 2))],
        [(0, (0, 0), (1, 1)), (2, (2, 0), (0, 1)),
         (1, (2, 1), (0, 2)), (3, (2, 2), (1, 2)),
         (0, (2, 3), (0, 3)), (4, (2, 4), (0, 4))],
    ]
    torch.manual_seed(9204)
    model = BatchTemplatePlan(shapes).to(device)
    scalar = TemplatePlan(len(shapes)).to(device)
    scalar.load_state_dict(model.state_dict())
    sizes = [3, 5, 7, 2, 9, 8]
    count, maximum = len(sizes), max(sizes)
    batch = {
        "q": torch.randn(count, 128, device=device),
        "ql": torch.randn(count, LEX, device=device),
        "n": torch.randn(count, maximum, 518, device=device),
        "nl": torch.randn(count, maximum, LEX * 2, device=device),
        "mention_mask": torch.arange(maximum, device=device)[None, :]
        < torch.tensor(sizes, device=device)[:, None],
    }
    ids = torch.arange(count, dtype=torch.long, device=device)
    targets = torch.zeros(count, MAX_SLOTS, maximum, dtype=torch.bool, device=device)
    assignments = torch.full((count, 4, MAX_SLOTS), -1, dtype=torch.long, device=device)
    contrast_ids = torch.full((count, 4), -1, dtype=torch.long, device=device)
    contrast_mask = torch.zeros(count, 4, dtype=torch.bool, device=device)
    for row, mentions in enumerate(sizes):
        for column in range(4):
            template = (row + column) % len(shapes)
            slots = model.slot_counts[template]
            if slots > mentions or column > 0 and row == 3 or column == 3 and row % 2:
                continue
            contrast_ids[row, column] = template
            assignments[row, column, :slots] = torch.arange(slots, device=device).flip(0)
            contrast_mask[row, column] = True
        for slot in range(model.slot_counts[row]):
            pointer = int(assignments[row, 0, slot])
            targets[row, slot, pointer] = True
            if slot % 2 == 0 and mentions > model.slot_counts[row]:
                targets[row, slot, mentions - 1] = True
    errors = {}

    def compare(name, actual, expected):
        torch.testing.assert_close(actual, expected, atol=1e-5, rtol=1e-4)
        value = float((actual - expected).abs().max().detach().cpu()) if actual.numel() else 0.0
        errors[name] = max(errors.get(name, 0.0), value)

    encoded_batch = model.encode_batch(batch)
    binding_batch = model.bind_batch(encoded_batch, ids)
    scores = model.score_batch(encoded_batch, ids, assignments[:, 0])
    scalar_losses = []
    for row, mentions in enumerate(sizes):
        example = {"q": batch["q"][row], "ql": batch["ql"][row],
                   "n": batch["n"][row, :mentions], "nl": batch["nl"][row, :mentions]}
        enc = scalar.encode(example)
        slots = model.slot_counts[row]
        binding = scalar.binding(enc, row, slots)
        compare("context", encoded_batch["context"][row], enc[0])
        compare("mentions", encoded_batch["mentions"][row, :mentions], enc[1])
        compare("rank", encoded_batch["rank"][row], enc[2])
        compare("unary", binding_batch["unary"][row, :slots, :mentions], binding[1])
        compare("left", binding_batch["left"][row, :mentions], binding[2])
        compare("right", binding_batch["right"][row, :mentions], binding[3])
        compare("gate", binding_batch["gate"][row, :slots, :slots], binding[4])
        compare("probability", binding_batch["probability"][row, :slots, :mentions], binding[5])
        assert torch.count_nonzero(binding_batch["probability"][row, slots:]) == 0
        assert torch.count_nonzero(binding_batch["probability"][row, :, mentions:]) == 0
        expected_score = scalar.score(
            enc, row, model.shapes[row], binding,
            assignments[row, 0, :slots].tolist())
        compare("score", scores[row], expected_score)
        mass = (binding[5] * targets[row, :slots, :mentions]).sum(dim=-1).clamp_min(1e-12)
        contrast = []
        for column in range(4):
            if not bool(contrast_mask[row, column]):
                continue
            template = int(contrast_ids[row, column])
            width = model.slot_counts[template]
            other = scalar.binding(enc, template, width)
            contrast.append(scalar.score(
                enc, template, model.shapes[template], other,
                assignments[row, column, :width].tolist()))
        scalar_losses.append(-enc[2][row] - mass.log().mean()
                             - torch.stack(contrast).log_softmax(dim=0)[0])
    batched_loss = model.loss_batch(
        batch, ids, targets, contrast_ids, assignments, contrast_mask)
    scalar_loss = torch.stack(scalar_losses).mean()
    compare("loss", batched_loss, scalar_loss)
    batched_loss.backward()
    scalar_loss.backward()
    for (name, actual), (expected_name, expected) in zip(
            model.named_parameters(), scalar.named_parameters(), strict=True):
        if name != expected_name or actual.grad is None or expected.grad is None:
            raise AssertionError(f"Missing or mismatched parameter gradient: {name}")
        if not bool(torch.isfinite(actual.grad).all()):
            raise AssertionError(f"Nonfinite parameter gradient: {name}")
        compare("gradient", actual.grad, expected.grad)
    if set(model.state_dict()) != set(scalar.state_dict()):
        raise AssertionError("Device metadata entered the export state")
    return {"device": str(device), "rows": count, "templates": len(shapes),
            "loss": float(batched_loss.detach().cpu()), "max_absolute_errors": errors,
            "parameter_tensors": len(model.state_dict()), "metadata_exported": False,
            "dataset_read": False}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--device", choices=("cpu", "cuda"), default="cpu")
    args = parser.parse_args()
    torch.set_num_threads(4)
    print(json.dumps(self_test(args.device), sort_keys=True), flush=True)
