import React from 'react';
import { Card, Col, Row, Skeleton, Space } from 'antd';

export const PageSkeleton: React.FC = () => (
  <Space direction="vertical" size="middle" style={{ width: '100%' }}>
    <Row gutter={[16, 16]}>
      {[0, 1, 2, 3].map((k) => (
        <Col xs={12} md={6} key={k}>
          <Card className="sp-card" size="small">
            <Skeleton active title={{ width: '50%' }} paragraph={{ rows: 1, width: '75%' }} />
          </Card>
        </Col>
      ))}
    </Row>
    <Card className="sp-card">
      <Skeleton active paragraph={{ rows: 6 }} />
    </Card>
  </Space>
);
