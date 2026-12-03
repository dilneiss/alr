<?php
// ALR V5 PHP integration example for /v1/systemone.

declare(strict_types=1);

function alr_decide(string $baseUrl, array $payload, string $apiKey = ''): array
{
    $url = rtrim($baseUrl, '/') . '/v1/systemone';
    $headers = ["Content-Type: application/json"];
    if ($apiKey !== '') {
        $headers[] = "Authorization: Bearer " . $apiKey;
    }

    $context = stream_context_create([
        'http' => [
            'method' => 'POST',
            'header' => implode("\r\n", $headers),
            'content' => json_encode($payload, JSON_THROW_ON_ERROR),
            'timeout' => 10,
        ],
    ]);

    $raw = file_get_contents($url, false, $context);
    if ($raw === false) {
        throw new RuntimeException("Request failed to {$url}");
    }
    return json_decode($raw, true, 512, JSON_THROW_ON_ERROR);
}

function alr_decisions(string $baseUrl, array $payload, string $apiKey = ''): array
{
    $url = rtrim($baseUrl, '/') . '/v1/decisions';
    $headers = ["Content-Type: application/json"];
    if ($apiKey !== '') {
        $headers[] = "Authorization: Bearer " . $apiKey;
    }
    $context = stream_context_create([
        'http' => [
            'method' => 'POST',
            'header' => implode("\r\n", $headers),
            'content' => json_encode($payload, JSON_THROW_ON_ERROR),
            'timeout' => 10,
        ],
    ]);
    $raw = file_get_contents($url, false, $context);
    if ($raw === false) {
        throw new RuntimeException("Request failed to {$url}");
    }
    return json_decode($raw, true, 512, JSON_THROW_ON_ERROR);
}

$sample = [
    'state' => 'Please cancel my pending wire transfer immediately.',
    'questions' => [
        'intent' => [
            'type' => 'choice',
            'instructions' => 'Classify customer support request',
            'criteria' => [
                'cancel_transfer' => 'cancel pending wire or bank transfer',
                'Refund_not_showing_up' => 'missing refund after return',
            ],
        ],
    ],
];

if (in_array('--dry-run', $argv ?? [], true)) {
    echo json_encode($sample, JSON_PRETTY_PRINT) . PHP_EOL;
} else {
    $base = getenv('ALR_BASE_URL') ?: 'http://127.0.0.1:3000';
    $key = getenv('ALR_API_KEY') ?: '';
    print_r(alr_decide($base, $sample, $key));
}
